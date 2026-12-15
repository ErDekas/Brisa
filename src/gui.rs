//! Ventana propia de brisa en Windows (Win32 + GDI, sin dependencias).
//! Reutiliza el editor, el historial, el completado y el resaltado de `App`;
//! cada comando se ejecuta con su salida capturada y se dibuja como un bloque.

use super::{fmt_code, fmt_dur, git_branch, pretty_dir, shell_command, shell_kind, shell_path};
use super::{App, Builtin, Glyphs, Key, MenuKind, Shell};
use super::layout::{self, Span};
use super::theme::{self, current as th};
use std::ffi::c_void;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ───────────────────────── FFI Win32 ─────────────────────────

type H = *mut c_void;
type WndProc = unsafe extern "system" fn(H, u32, usize, isize) -> isize;

#[repr(C)]
struct WndClassExW {
    size: u32,
    style: u32,
    proc_: Option<WndProc>,
    cls_extra: i32,
    wnd_extra: i32,
    instance: H,
    icon: H,
    cursor: H,
    background: H,
    menu_name: *const u16,
    class_name: *const u16,
    icon_sm: H,
}
#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}
#[repr(C)]
struct Msg {
    hwnd: H,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: Point,
    private: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
/// Datos de WM_GETMINMAXINFO (tamaños mínimo y máximo de la ventana).
#[repr(C)]
struct MinMaxInfo {
    reserved: Point,
    max_size: Point,
    max_pos: Point,
    min_track: Point,
    max_track: Point,
}
#[repr(C)]
struct PaintStruct {
    hdc: H,
    erase: i32,
    rc: Rect,
    restore: i32,
    inc_update: i32,
    reserved: [u8; 32],
}
#[repr(C)]
struct Size {
    cx: i32,
    cy: i32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(c: *const WndClassExW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: H, menu: H, inst: H, param: *mut c_void) -> H;
    fn DefWindowProcW(h: H, m: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(m: *mut Msg, h: H, a: u32, b: u32) -> i32;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(h: H, m: u32, w: usize, l: isize) -> i32;
    fn InvalidateRect(h: H, r: *const Rect, erase: i32) -> i32;
    fn BeginPaint(h: H, p: *mut PaintStruct) -> H;
    fn EndPaint(h: H, p: *const PaintStruct) -> i32;
    fn GetClientRect(h: H, r: *mut Rect) -> i32;
    fn GetWindowRect(h: H, r: *mut Rect) -> i32;
    fn LoadCursorW(inst: H, name: *const u16) -> H;
    fn LoadIconW(inst: H, name: *const u16) -> H;
    fn GetKeyState(vk: i32) -> i16;
    fn SetCapture(h: H) -> H;
    fn ReleaseCapture() -> i32;
    fn MessageBoxW(h: H, text: *const u16, caption: *const u16, flags: u32) -> i32;
    fn SetProcessDPIAware() -> i32;
    fn FillRect(dc: H, r: *const Rect, brush: H) -> i32;
    fn GetDC(h: H) -> H;
    fn ReleaseDC(h: H, dc: H) -> i32;
    fn OpenClipboard(h: H) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(fmt: u32) -> H;
    fn SetClipboardData(fmt: u32, mem: H) -> H;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(h: i32, w: i32, esc: i32, ori: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32, outp: u32, clip: u32, quality: u32, pitch: u32, face: *const u16) -> H;
    fn SelectObject(dc: H, o: H) -> H;
    fn DeleteObject(o: H) -> i32;
    fn SetTextColor(dc: H, c: u32) -> u32;
    fn SetBkMode(dc: H, mode: i32) -> i32;
    fn TextOutW(dc: H, x: i32, y: i32, s: *const u16, n: i32) -> i32;
    fn GetTextExtentPoint32W(dc: H, s: *const u16, n: i32, sz: *mut Size) -> i32;
    fn CreateSolidBrush(c: u32) -> H;
    fn CreateCompatibleDC(dc: H) -> H;
    fn CreateCompatibleBitmap(dc: H, w: i32, h: i32) -> H;
    fn BitBlt(dst: H, x: i32, y: i32, w: i32, h: i32, src: H, sx: i32, sy: i32, rop: u32) -> i32;
    fn DeleteDC(dc: H) -> i32;
    fn GetDeviceCaps(dc: H, idx: i32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> H;
    fn GlobalAlloc(flags: u32, bytes: usize) -> H;
    fn GlobalLock(h: H) -> *mut c_void;
    fn GlobalUnlock(h: H) -> i32;
    fn GlobalFree(h: H) -> H;
}
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: H, attr: u32, val: *const c_void, size: u32) -> i32;
}

const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_GETMINMAXINFO: u32 = 0x0024;
const SIZE_MINIMIZED: usize = 1;
/// Tamaño mínimo de la ventana, en celdas.
const MIN_COLS: i32 = 30;
const MIN_ROWS: i32 = 6;
const WM_CLOSE: u32 = 0x0010;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_APP: u32 = 0x8000;
const WM_APP_THEME: u32 = 0x8001;
const CF_UNICODETEXT: u32 = 13;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn key_down(vk: i32) -> bool {
    unsafe { GetKeyState(vk) as u16 & 0x8000 != 0 }
}

/// Traduce los colores ANSI que usa `App::colors()` a colores de la ventana.
fn ansi(c: &str) -> u32 {
    match c {
        super::GREEN => th().green,
        super::RED => th().red,
        super::YELLOW => th().yellow,
        super::BLUE => th().blue,
        super::MAGENTA => th().magenta,
        super::CYAN => th().cyan,
        super::GRAY => th().gray,
        _ => th().fg,
    }
}

// ───────────────────────── Estado ─────────────────────────

struct Block {
    id: u64,
    dir: String,
    branch: Option<String>,
    time: String,
    cmd: Vec<(char, &'static str)>,
    lines: Vec<String>,
    code: Option<i32>,
    note: Option<String>,
    start: Instant,
    dur: Duration,
}

struct State {
    app: App,
    blocks: Vec<Block>,
    next_id: u64,
    running: Option<u32>, // PID del comando en curso
    hwnd: isize,
    font: isize,
    cw: i32,
    chh: i32,
    pad: i32,
    min_w: i32, // tamaño mínimo de la ventana (con bordes y barra de título)
    min_h: i32,
    scroll: usize, // filas desde abajo
    surrogate: Option<u16>,
    sel: Option<Sel>,
    drag_from: Option<(usize, usize)>,
    dragging: bool,
    view: View,
    /// Acción del portapapeles pendiente: se ejecuta con el candado ya suelto.
    action: Option<Action>,
}

/// Selección con el ratón. Cada punto es (fila contada desde abajo, columna):
/// no cambia al desplazar la vista.
#[derive(Clone, Copy)]
struct Sel {
    anchor: (usize, usize),
    head: (usize, usize),
}

/// Lo que se vio en el último dibujado (para convertir el ratón en celdas).
#[derive(Clone, Copy, Default)]
struct View {
    total: usize,
    first: usize,
    vis: usize,
    cols: usize,
}

enum Action {
    Copy(String),
    Paste,
}

/// PID del comando en curso (legible sin candado, también desde el gancho de pánico).
static RUNNING_PID: AtomicU32 = AtomicU32::new(0);

impl State {
    fn block(&mut self, id: u64) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|b| b.id == id)
    }
    fn refresh_ctx(&mut self) {
        self.app.ctx_dir = pretty_dir();
        self.app.ctx_branch = git_branch();
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static DIRTY: AtomicBool = AtomicBool::new(false);

fn notify(hwnd: isize) {
    if !DIRTY.swap(true, Ordering::AcqRel) {
        unsafe { PostMessageW(hwnd as H, WM_APP, 0, 0) };
    }
}

// ───────────────────────── Ejecución ─────────────────────────

fn gui_command(line: &str) -> Command {
    // Sin consola, los programas escriben en la página de códigos OEM: forzamos UTF-8.
    let wrapped = match shell_kind(&shell_path()) {
        Shell::Cmd => format!("chcp 65001>nul & {}", line),
        Shell::Pwsh => format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {}", line),
        Shell::Posix => line.to_string(),
    };
    let (mut c, _) = shell_command(&wrapped);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW); // que no aparezca una consola negra
    }
    c
}

fn strip_ansi(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') {
                it.next();
                while let Some(&n) = it.peek() {
                    it.next();
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
        } else if c != '\r' && c != '\n' {
            o.push(if c == '\t' { ' ' } else { c });
        }
    }
    o
}

/// Añade o reescribe la última línea del bloque.
fn commit(id: u64, bytes: &[u8], fresh: &mut bool) {
    let line = strip_ansi(&String::from_utf8_lossy(bytes));
    if let Some(st) = STATE.lock().unwrap().as_mut() {
        st.sel = None; // llega salida nueva: las filas se desplazan
        if let Some(b) = st.block(id) {
            match b.lines.last_mut() {
                Some(l) if !*fresh => *l = line,
                _ => b.lines.push(line),
            }
        }
    }
    *fresh = false;
}

/// Lee la salida en vivo. `\r` (barras de progreso) reescribe la línea actual.
fn pump(mut r: impl Read, id: u64, hwnd: isize) {
    let mut buf = [0u8; 4096];
    let mut cur: Vec<u8> = Vec::new();
    let mut fresh = true; // la línea en curso aún no está en el bloque
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &byte in &buf[..n] {
            match byte {
                b'\n' => {
                    if fresh || !cur.is_empty() {
                        commit(id, &cur, &mut fresh);
                    }
                    cur.clear();
                    fresh = true;
                }
                b'\r' => {
                    if !cur.is_empty() {
                        commit(id, &cur, &mut fresh);
                    }
                    cur.clear();
                }
                _ => cur.push(byte),
            }
        }
        if !cur.is_empty() {
            commit(id, &cur, &mut fresh); // muestra también líneas a medias
        }
        notify(hwnd);
    }
}

fn start(st: &mut State, line: &str, id: u64) {
    let hwnd = st.hwnd;
    let mut child = match gui_command(line).spawn() {
        Ok(c) => c,
        Err(e) => {
            if let Some(b) = st.block(id) {
                b.code = Some(127);
                b.note = Some(format!("no se pudo ejecutar: {}", e));
            }
            return;
        }
    };
    st.running = Some(child.id());
    RUNNING_PID.store(child.id(), Ordering::Relaxed);
    let out = child.stdout.take();
    let err = child.stderr.take();
    std::thread::spawn(move || {
        if let Some(e) = err {
            std::thread::spawn(move || pump(e, id, hwnd));
        }
        if let Some(o) = out {
            std::thread::spawn(move || pump(o, id, hwnd));
        }
        // Esperamos al proceso, no a las tuberías: algún subproceso en segundo
        // plano podría dejarlas abiertas y el bloque no terminaría nunca.
        let (code, note) = match child.wait() {
            Ok(s) => super::sys::status(s),
            Err(e) => (1, Some(e.to_string())),
        };
        std::thread::sleep(Duration::from_millis(150)); // deja llegar la última salida
        RUNNING_PID.store(0, Ordering::Relaxed);
        if let Some(st) = STATE.lock().unwrap().as_mut() {
            st.sel = None;
            st.running = None;
            st.app.last_ok = code == 0;
            if let Some(b) = st.block(id) {
                b.code = Some(code);
                b.note = note;
                b.dur = b.start.elapsed();
            }
            st.refresh_ctx();
        }
        notify(hwnd);
    });
}

fn kill_pid(pid: u32) {
    if pid == 0 {
        return;
    }
    // /T mata también a los procesos hijos (cmd → ping, etc.)
    let mut c = Command::new("taskkill");
    c.args(["/T", "/F", "/PID", &pid.to_string()]);
    c.stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = c.spawn();
}

fn kill_running(st: &State) {
    if let Some(pid) = st.running {
        kill_pid(pid);
    }
}

fn submit(st: &mut State) {
    if st.running.is_some() {
        return; // un comando cada vez
    }
    let app = &mut st.app;
    let line: String = app.buf.iter().collect();
    let trimmed = line.trim().to_string();
    let cmd: Vec<(char, &'static str)> = app.buf.iter().cloned().zip(app.colors()).collect();
    app.buf.clear();
    app.cur = 0;
    app.scroll = 0;
    app.hist_idx = None;
    app.menu = None;
    if trimmed.is_empty() {
        return;
    }
    app.push_hist(&trimmed);
    let to_run = st.app.expand_alias(&trimmed);
    let id = st.next_id;
    st.next_id += 1;
    let mut b = Block {
        id,
        dir: st.app.ctx_dir.clone(),
        branch: st.app.ctx_branch.clone(),
        time: super::sys::clock(),
        cmd,
        lines: Vec::new(),
        code: None,
        note: None,
        start: Instant::now(),
        dur: Duration::ZERO,
    };
    match st.app.run_builtin(&to_run) {
        Some(Builtin::Exit) => unsafe {
            PostMessageW(st.hwnd as H, WM_CLOSE, 0, 0);
        },
        Some(Builtin::Clear) => st.blocks.clear(),
        Some(Builtin::Done(code, note, text)) => {
            b.lines = text.lines().map(String::from).collect();
            b.code = Some(code);
            b.note = note;
            b.dur = b.start.elapsed();
            st.app.last_ok = code == 0;
            st.blocks.push(b);
            st.refresh_ctx();
            unsafe { PostMessageW(st.hwnd as H, WM_APP_THEME, 0, 0) };
        }
        None => {
            st.blocks.push(b);
            start(st, &to_run, id);
        }
    }
}

// ───────────────────────── Portapapeles ─────────────────────────
// Estas funciones NO deben llamarse con el candado de STATE puesto: Windows
// envía WM_DESTROYCLIPBOARD a la ventana propietaria dentro de EmptyClipboard,
// y ese mensaje volvería a entrar en `wndproc` y se bloquearía.

/// El portapapeles lo puede tener abierto otra aplicación un instante: reintentamos.
fn open_clipboard(hwnd: H) -> bool {
    for _ in 0..10 {
        if unsafe { OpenClipboard(hwnd) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn get_clipboard(hwnd: H) -> Option<String> {
    if !open_clipboard(hwnd) {
        return None;
    }
    let mut text = None;
    unsafe {
        let h = GetClipboardData(CF_UNICODETEXT);
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                text = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
    }
    text
}

fn set_clipboard(hwnd: H, text: &str) -> bool {
    let w = wide(text);
    unsafe {
        let mem = GlobalAlloc(0x0002, w.len() * 2); // GMEM_MOVEABLE
        if mem.is_null() {
            return false;
        }
        let p = GlobalLock(mem) as *mut u16;
        if p.is_null() {
            GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        GlobalUnlock(mem);
        if !open_clipboard(hwnd) {
            GlobalFree(mem);
            return false;
        }
        EmptyClipboard();
        let ok = !SetClipboardData(CF_UNICODETEXT, mem).is_null();
        CloseClipboard();
        if !ok {
            GlobalFree(mem); // si falla, la memoria sigue siendo nuestra
        }
        ok
    }
}

/// Inserta el texto pegado en la línea de entrada (de una vez, no tecla a tecla).
/// Los saltos de línea y tabuladores pasan a ser espacios.
fn paste_text(st: &mut State, text: &str) {
    if st.running.is_some() {
        return;
    }
    let chars: Vec<char> = text
        .trim_end_matches(['\r', '\n'])
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    if chars.is_empty() {
        return;
    }
    st.sel = None;
    st.scroll = 0;
    let app = &mut st.app;
    let n = chars.len();
    app.buf.splice(app.cur..app.cur, chars);
    app.cur += n;
    app.after_edit();
}

/// Lo que copian Ctrl+Shift+C y Ctrl+Insert: la selección o, si no hay, la salida del último bloque.
fn copy_text(st: &State) -> Option<String> {
    selection_text(st).or_else(|| st.blocks.last().map(|b| b.lines.join("\r\n")))
}

// ───────────────────────── Selección con el ratón ─────────────────────────

/// Pone los dos extremos en orden de lectura (antes, después).
fn ordered(s: Sel) -> ((usize, usize), (usize, usize)) {
    let key = |p: (usize, usize)| (std::cmp::Reverse(p.0), p.1);
    if key(s.anchor) <= key(s.head) {
        (s.anchor, s.head)
    } else {
        (s.head, s.anchor)
    }
}

fn mouse_xy(lp: isize) -> (i32, i32) {
    ((lp & 0xFFFF) as u16 as i16 as i32, ((lp >> 16) & 0xFFFF) as u16 as i16 as i32)
}

/// Celda (fila desde abajo, columna) bajo un punto de la ventana.
fn cell_at(st: &State, (x, y): (i32, i32)) -> (usize, usize) {
    let v = st.view;
    if v.total == 0 {
        return (0, 0);
    }
    let col = (((x - st.pad).max(0) / st.cw.max(1)) as usize).min(v.cols.saturating_sub(1));
    let r = (((y - st.pad).max(0) / st.chh.max(1)) as usize).min(v.vis.saturating_sub(1));
    let idx = (v.first + r).min(v.total - 1);
    (v.total - 1 - idx, col)
}

fn row_chars(r: &Row) -> Vec<char> {
    r.spans.iter().flat_map(|(t, _)| t.chars()).collect()
}

/// Rango (inicio, fin) de la palabra bajo la celda, si hay.
fn word_at(st: &State, (rfb, col): (usize, usize)) -> Option<((usize, usize), (usize, usize))> {
    let built = build_rows(st, st.view.cols.max(1), rfb + 1);
    let n = built.rows.len();
    let chars = row_chars(built.rows.get(n.checked_sub(1 + rfb)?)?);
    if col >= chars.len() || chars[col].is_whitespace() {
        return None;
    }
    let (mut a, mut b) = (col, col);
    while a > 0 && !chars[a - 1].is_whitespace() {
        a -= 1;
    }
    while b + 1 < chars.len() && !chars[b + 1].is_whitespace() {
        b += 1;
    }
    Some(((rfb, a), (rfb, b)))
}

/// Texto seleccionado. No incluye el margen ni el símbolo del prompt, y las líneas
/// largas que solo se partieron por el ancho de la ventana se unen otra vez.
fn selection_text(st: &State) -> Option<String> {
    let (a, b) = ordered(st.sel?);
    if st.view.cols == 0 {
        return None;
    }
    let built = build_rows(st, st.view.cols, a.0 + 1);
    let n = built.rows.len();
    let mut out = String::new();
    let mut first = true;
    for rfb in (b.0..=a.0).rev() {
        let Some(i) = n.checked_sub(1 + rfb) else { continue };
        let r = &built.rows[i];
        let chars = row_chars(r);
        let from = (if rfb == a.0 { a.1 } else { 0 }).max(r.skip);
        let to = if rfb == b.0 { (b.1 + 1).min(chars.len()) } else { chars.len() };
        let mut piece: String = if from < to { chars[from..to].iter().collect() } else { String::new() };
        // Solo se quitan los espacios del final si la fila no continúa en la siguiente.
        let continues = rfb > b.0 && n.checked_sub(rfb).is_some_and(|j| built.rows[j].cont);
        if !continues {
            piece.truncate(piece.trim_end().len());
        }
        if !first && !r.cont {
            out.push_str("\r\n");
        }
        out.push_str(&piece);
        first = false;
    }
    Some(out)
}

/// Mezcla dos colores COLORREF: `t` por ciento de `b` sobre `a`.
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let ch = |sh: u32| {
        let (x, y) = ((a >> sh) & 0xFF, (b >> sh) & 0xFF);
        ((x * (100 - t) + y * t) / 100) << sh
    };
    ch(0) | ch(8) | ch(16)
}

// ───────────────────────── Dibujo ─────────────────────────

struct Row {
    spans: Vec<Span>,
    bg: Option<u32>,
    /// Celdas del principio que son decoración (margen, prompt) y no se copian.
    skip: usize,
    /// Continuación de la fila anterior (la línea se partió por el ancho).
    cont: bool,
}

impl Row {
    fn skip(mut self, n: usize) -> Self {
        self.skip = n;
        self
    }
    fn cont(mut self, c: bool) -> Self {
        self.cont = c;
        self
    }
}

fn row(spans: Vec<Span>, bg: Option<u32>) -> Row {
    Row { spans, bg, skip: 0, cont: false }
}

fn colored(chars: &[(char, &'static str)]) -> Vec<Span> {
    let mut v: Vec<Span> = Vec::new();
    for &(ch, c) in chars {
        let col = ansi(c);
        match v.last_mut() {
            Some((s, last)) if *last == col => s.push(ch),
            _ => v.push((ch.to_string(), col)),
        }
    }
    v
}

fn context_spans(dir: &str, branch: &Option<String>) -> Vec<Span> {
    let mut v = vec![(format!(" {}", dir), th().blue)];
    if let Some(b) = branch {
        v.push((format!("  ({})", b), th().magenta));
    }
    v
}

/// Filas de un texto largo, partido al ancho de la ventana y con un espacio de margen.
fn text_rows(text: &str, color: u32, cols: usize) -> Vec<Row> {
    let margin = cols > 2; // con ventanas diminutas no hay sitio para el margen
    layout::wrap(&[(text.to_string(), color)], cols.saturating_sub(margin as usize).max(1))
        .into_iter()
        .enumerate()
        .map(|(i, mut r)| {
            if margin {
                r.insert(0, (" ".to_string(), color));
            }
            row(r, None).skip(margin as usize).cont(i > 0)
        })
        .collect()
}

/// Filas de un bloque, construidas de abajo arriba y solo hasta tener `need`
/// (así un historial enorme no frena el redibujado). `true` = se incluyó entero.
fn block_rows(b: &Block, g: &Glyphs, cols: usize, need: usize) -> (Vec<Row>, bool) {
    let mut up: Vec<Row> = Vec::new(); // de abajo arriba
    up.push(row(vec![], None));
    let status = match b.code {
        None => vec![(" ● ejecutando…  (Ctrl+C para detener)".to_string(), th().gray)],
        Some(0) => vec![(format!(" {}", g.ok), th().green), (format!(" {}", fmt_dur(b.dur)), th().gray)],
        Some(c) => vec![
            (format!(" {} {}", g.err, fmt_code(c)), th().red),
            (format!(" · {}", fmt_dur(b.dur)), th().gray),
        ],
    };
    up.push(row(layout::clip(&status, cols), None));
    if let Some(n) = &b.note {
        up.extend(text_rows(n, th().red, cols).into_iter().rev());
    }
    let mut complete = true;
    for l in b.lines.iter().rev() {
        if up.len() >= need {
            complete = false;
            break;
        }
        up.extend(text_rows(l, th().fg, cols).into_iter().rev());
    }
    if complete {
        let mut cmd = vec![(format!(" {} ", g.prompt), th().magenta)];
        let prefix = layout::cells(&cmd);
        cmd.extend(colored(&b.cmd));
        let cmd_rows = layout::wrap(&cmd, cols);
        up.extend(cmd_rows.into_iter().enumerate().rev().map(|(i, r)| {
            row(r, Some(th().block_bg)).skip(if i == 0 { prefix } else { 0 }).cont(i > 0)
        }));
        let mut head = context_spans(&b.dir, &b.branch);
        head.push((format!("   {}", b.time), th().gray));
        up.push(row(layout::clip(&head, cols), Some(th().block_bg)));
    }
    up.reverse();
    (up, complete)
}

struct Built {
    rows: Vec<Row>,
    /// Fila y columna del cursor (no hay mientras corre un comando).
    caret: Option<(usize, usize)>,
    /// `false` si se omitieron filas antiguas porque no hacían falta.
    complete: bool,
}

/// Construye las filas para el ancho `cols`; solo las últimas `need` si hay más.
fn build_rows(st: &State, cols: usize, need: usize) -> Built {
    let g = &st.app.g;
    let app = &st.app;

    // Zona de entrada (abajo del todo). Mientras corre un comando no hay (como en Warp).
    let mut zone: Vec<Row> = Vec::new();
    let mut caret_in_zone = None;
    if st.running.is_none() {
        zone.push(row(layout::clip(&context_spans(&app.ctx_dir, &app.ctx_branch), cols), None));
        let pc = if app.last_ok { th().magenta } else { th().red };
        let mut input = vec![(format!(" {} ", g.prompt), pc)];
        let prefix = layout::cells(&input);
        let chars: Vec<(char, &'static str)> = app.buf.iter().cloned().zip(app.colors()).collect();
        input.extend(colored(&chars));
        if let Some(gh) = app.ghost() {
            input.push((gh, th().gray));
        }
        // La línea se parte en varias filas: el cursor siempre queda a la vista.
        let mut lines = layout::wrap(&input, cols);
        let (r, c) = layout::caret(prefix + app.cur, cols);
        while lines.len() <= r {
            lines.push(Vec::new());
        }
        caret_in_zone = Some((zone.len() + r, c));
        zone.extend(lines.into_iter().enumerate().map(|(i, l)| {
            row(l, None).skip(if i == 0 { prefix } else { 0 }).cont(i > 0)
        }));

        if let Some(m) = &app.menu {
            let n = m.items.len();
            if n == 0 {
                zone.push(row(vec![("   sin coincidencias".into(), th().gray)], None));
            } else {
                let maxv = 8;
                let sel = m.sel.unwrap_or(0);
                let top = if sel >= maxv { sel + 1 - maxv } else { 0 };
                for i in top..n.min(top + maxv) {
                    if m.sel == Some(i) {
                        let l = [(format!(" {} {}", g.bar, m.items[i]), th().cyan)];
                        zone.push(row(layout::clip(&l, cols), Some(th().block_bg)));
                    } else {
                        let l = [(format!("   {}", m.items[i]), th().fg)];
                        zone.push(row(layout::clip(&l, cols), None));
                    }
                }
                let label = if m.kind == MenuKind::History { "historial" } else { "completar" };
                let foot = [(format!("   {} · {} · ↑↓/Tab · Enter · Esc", label, n), th().gray)];
                zone.push(row(layout::clip(&foot, cols), None));
            }
        }
    }

    // Bloques: de los más recientes a los más antiguos, hasta tener las filas necesarias.
    let need_blocks = need.saturating_sub(zone.len());
    let mut parts: Vec<Vec<Row>> = Vec::new();
    let mut count = 0;
    let mut complete = true;
    for b in st.blocks.iter().rev() {
        if count >= need_blocks {
            complete = false;
            break;
        }
        let (r, whole) = block_rows(b, g, cols, need_blocks - count);
        count += r.len();
        parts.push(r);
        if !whole {
            complete = false;
            break;
        }
    }
    parts.reverse();
    let mut rows: Vec<Row> = parts.into_iter().flatten().collect();
    let caret = caret_in_zone.map(|(r, c)| (rows.len() + r, c));
    rows.extend(zone);
    Built { rows, caret, complete }
}

fn paint(st: &mut State, hwnd: H) {
    unsafe {
        let mut ps: PaintStruct = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right.max(1), rc.bottom.max(1));

        // Doble búfer para que no parpadee
        let mdc = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, w, h);
        let old_bmp = SelectObject(mdc, bmp);
        let old_font = SelectObject(mdc, st.font as H);
        let bg = CreateSolidBrush(th().bg);
        FillRect(mdc, &rc, bg);
        DeleteObject(bg);
        SetBkMode(mdc, 1); // TRANSPARENT

        let cols = ((w - 2 * st.pad) / st.cw).max(1) as usize;
        let vis = ((h - 2 * st.pad) / st.chh).max(1) as usize;
        let built = build_rows(st, cols, vis + st.scroll);
        let (rows, caret) = (built.rows, built.caret);
        let total = rows.len();
        if built.complete {
            st.scroll = st.scroll.min(total.saturating_sub(vis));
        }
        let first = total.saturating_sub(vis + st.scroll);
        st.view = View { total, first, vis, cols };
        let sel = st.sel.map(ordered);
        let sel_brush = CreateSolidBrush(mix(th().bg, th().blue, 45));
        let block_brush = CreateSolidBrush(th().block_bg);

        for (i, r) in rows[first..total.min(first + vis)].iter().enumerate() {
            let y = st.pad + i as i32 * st.chh;
            if r.bg.is_some() {
                let br = Rect { left: st.pad / 2, top: y, right: w - st.pad / 2, bottom: y + st.chh };
                FillRect(mdc, &br, block_brush);
            }
            if let Some((a, b)) = sel {
                let rfb = total - 1 - (first + i);
                if rfb <= a.0 && rfb >= b.0 {
                    let len = layout::cells(&r.spans);
                    let start = (if rfb == a.0 { a.1 } else { 0 }).max(r.skip);
                    let end = if rfb == b.0 { b.1 } else { len.saturating_sub(1) };
                    if end >= start {
                        let hr = Rect {
                            left: st.pad + start as i32 * st.cw,
                            top: y,
                            right: st.pad + (end + 1) as i32 * st.cw,
                            bottom: y + st.chh,
                        };
                        FillRect(mdc, &hr, sel_brush);
                    }
                }
            }
            let mut x = st.pad;
            for (text, color) in &r.spans {
                let wtext: Vec<u16> = text.encode_utf16().collect();
                SetTextColor(mdc, *color);
                TextOutW(mdc, x, y, wtext.as_ptr(), wtext.len() as i32);
                x += text.chars().count() as i32 * st.cw;
            }
        }
        DeleteObject(block_brush);
        DeleteObject(sel_brush);

        if let Some((caret_row, caret_col)) = caret.filter(|(r, _)| *r >= first && *r < first + vis) {
            let y = st.pad + (caret_row - first) as i32 * st.chh;
            let x = st.pad + caret_col as i32 * st.cw;
            let cb = CreateSolidBrush(th().fg);
            FillRect(mdc, &Rect { left: x, top: y + 1, right: x + 2, bottom: y + st.chh - 1 }, cb);
            DeleteObject(cb);
        }

        BitBlt(dc, 0, 0, w, h, mdc, 0, 0, 0x00CC_0020); // SRCCOPY
        SelectObject(mdc, old_font);
        SelectObject(mdc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mdc);
        EndPaint(hwnd, &ps);
    }
}

// ───────────────────────── Teclado ─────────────────────────

fn on_key(st: &mut State, k: Key) {
    // Con texto seleccionado, Ctrl+C copia (como en Windows Terminal) en vez de interrumpir.
    if k == Key::Ctrl(b'c') && st.sel.is_some() {
        st.action = selection_text(st).map(Action::Copy);
        st.sel = None;
        return;
    }
    st.scroll = 0;
    st.sel = None;

    if st.running.is_some() {
        // Hasta que termine el comando solo se atiende Ctrl+C.
        if k == Key::Ctrl(b'c') {
            kill_running(st);
        }
        return;
    }

    match k {
        Key::Enter => {
            let menu_sel = st.app.menu.as_ref().is_some_and(|m| m.sel.is_some());
            if menu_sel {
                st.app.handle(Key::Enter);
            } else {
                submit(st);
            }
        }
        Key::Ctrl(b'c') => {
            if st.running.is_some() {
                kill_running(st);
            } else {
                st.app.buf.clear();
                st.app.cur = 0;
                st.app.menu = None;
            }
        }
        Key::Ctrl(b'l') => st.blocks.clear(),
        Key::Ctrl(b'v') => st.action = Some(Action::Paste),
        k => {
            if !st.app.handle(k) {
                unsafe { PostMessageW(st.hwnd as H, WM_CLOSE, 0, 0) };
            }
        }
    }
}

fn char_key(st: &mut State, c: u32) -> Option<Key> {
    Some(match c {
        9 => return None, // Tab llega por WM_KEYDOWN (para distinguir Shift+Tab)
        13 => Key::Enter,
        8 => Key::Backspace,
        27 => Key::Esc,
        127 => Key::AltBackspace,
        1..=26 => Key::Ctrl(c as u8 + b'a' - 1),
        0xD800..=0xDBFF => {
            st.surrogate = Some(c as u16);
            return None;
        }
        0xDC00..=0xDFFF => {
            let hi = st.surrogate.take()?;
            Key::Char(char::decode_utf16([hi, c as u16]).next()?.ok()?)
        }
        _ => Key::Char(char::from_u32(c)?),
    })
}

/// Atiende un mensaje con el estado ya bloqueado. `true` = lo hemos gestionado.
unsafe fn handle_msg(st: &mut State, hwnd: H, msg: u32, wp: usize, lp: isize) -> bool {
    match msg {
        WM_PAINT => {
            paint(st, hwnd);
            true
        }
        WM_SIZE => {
            st.sel = None; // al cambiar el ancho, las filas se recolocan
            // Minimizada no hay nada que dibujar.
            if wp != SIZE_MINIMIZED {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            true
        }
        WM_GETMINMAXINFO => {
            // Que no se pueda encoger hasta dejarla inservible.
            let mmi = &mut *(lp as *mut MinMaxInfo);
            mmi.min_track = Point { x: st.min_w, y: st.min_h };
            true
        }
        WM_APP => {
            DIRTY.store(false, Ordering::Release);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            true
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) as u16 as i16) as i32;
            let lines = (delta.abs() / 40).max(1) as usize;
            st.scroll = if delta > 0 { st.scroll + lines } else { st.scroll.saturating_sub(lines) };
            InvalidateRect(hwnd, std::ptr::null(), 0);
            true
        }
        // ── ratón: seleccionar para copiar ──
        WM_LBUTTONDOWN => {
            st.sel = None;
            st.drag_from = Some(cell_at(st, mouse_xy(lp)));
            st.dragging = true;
            InvalidateRect(hwnd, std::ptr::null(), 0);
            true
        }
        WM_LBUTTONDBLCLK => {
            // Doble clic: selecciona la palabra.
            let p = cell_at(st, mouse_xy(lp));
            st.sel = word_at(st, p).map(|(a, b)| Sel { anchor: a, head: b });
            st.dragging = false;
            st.drag_from = None;
            InvalidateRect(hwnd, std::ptr::null(), 0);
            true
        }
        WM_MOUSEMOVE => {
            if st.dragging && wp & 1 != 0 {
                // MK_LBUTTON
                let (x, y) = mouse_xy(lp);
                // Arrastrando fuera de la ventana, la vista se desplaza.
                let bottom = st.pad + st.view.vis as i32 * st.chh;
                if y < 0 {
                    st.scroll += 1;
                } else if y > bottom {
                    st.scroll = st.scroll.saturating_sub(1);
                }
                let head = cell_at(st, (x, y));
                if let Some(o) = st.drag_from {
                    if st.sel.is_some() || head != o {
                        st.sel = Some(Sel { anchor: o, head });
                    }
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            true
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            st.dragging = false;
            st.drag_from = None;
            true
        }
        WM_RBUTTONUP => {
            // Clic derecho: copia la selección o, si no hay, pega.
            match selection_text(st) {
                Some(t) => {
                    st.action = Some(Action::Copy(t));
                    st.sel = None;
                }
                None => st.action = Some(Action::Paste),
            }
            InvalidateRect(hwnd, std::ptr::null(), 0);
            true
        }
        WM_KEYDOWN => {
            let ctrl = key_down(0x11);
            let shift = key_down(0x10);
            let k = match wp {
                0x25 if ctrl => Some(Key::WordLeft),
                0x27 if ctrl => Some(Key::WordRight),
                0x25 => Some(Key::Left),
                0x27 => Some(Key::Right),
                0x26 => Some(Key::Up),
                0x28 => Some(Key::Down),
                0x24 => Some(Key::Home),
                0x23 => Some(Key::End),
                0x2E => Some(Key::Delete),
                0x09 if shift => Some(Key::BackTab),
                0x09 => Some(Key::Tab),
                // Mayús+Insertar pega y Ctrl+Insertar copia (atajos clásicos de Windows)
                0x2D if shift => {
                    st.action = Some(Action::Paste);
                    None
                }
                0x2D if ctrl => {
                    st.action = copy_text(st).map(Action::Copy);
                    st.sel = None;
                    None
                }
                0x21 | 0x22 => {
                    let page = 10;
                    st.scroll = if wp == 0x21 { st.scroll + page } else { st.scroll.saturating_sub(page) };
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    None
                }
                _ => None,
            };
            match k {
                Some(k) => {
                    on_key(st, k);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                    true
                }
                None => matches!(wp, 0x21 | 0x22) || (wp == 0x2D && (ctrl || shift)),
            }
        }
        WM_CHAR => {
            if wp == 20 && key_down(0x10) {
                cycle_theme(st);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            } else if wp == 3 && key_down(0x10) {
                // Ctrl+Mayús+C: copia la selección o, si no hay, la salida del último bloque.
                st.action = copy_text(st).map(Action::Copy);
                st.sel = None;
            } else if let Some(k) = char_key(st, wp as u32) {
                on_key(st, k);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            true
        }
        _ => false,
    }
}

unsafe extern "system" fn wndproc(hwnd: H, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    // Nunca llamamos a DefWindowProcW, ni a nada que envíe mensajes a esta ventana
    // (portapapeles, captura del ratón), con el candado puesto: se bloquearía.
    let (handled, action) = {
        let mut guard = STATE.lock().unwrap();
        match guard.as_mut() {
            None => (false, None),
            Some(st) => {
                let h = handle_msg(st, hwnd, msg, wp, lp);
                (h, st.action.take())
            }
        }
    };
    if handled {
        match msg {
            WM_LBUTTONDOWN => {
                SetCapture(hwnd); // seguir el ratón aunque salga de la ventana
            }
            WM_LBUTTONUP => {
                ReleaseCapture();
            }
            _ => {}
        }
    }
    match action {
        Some(Action::Copy(text)) => {
            set_clipboard(hwnd, &text);
        }
        Some(Action::Paste) => {
            if let Some(text) = get_clipboard(hwnd) {
                if let Some(st) = STATE.lock().unwrap().as_mut() {
                    paste_text(st, &text);
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }
        None => {}
    }
    if handled {
        return 0;
    }
    if msg == WM_APP_THEME {
        // Fuera del candado: DWM puede enviar mensajes a la ventana.
        apply_titlebear(hwnd);
        InvalidateRect(hwnd, std::ptr::null(), 0);
        return 0;
    }
    if msg == WM_DESTROY {
        if let Some(st) = STATE.lock().unwrap().as_ref() {
            kill_running(st);
        }
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// Si brisa se cae por un error interno: apunta el motivo en `~/.brisa/crash.log`,
/// no deja huérfano el comando en curso y avisa con un cuadro de diálogo
/// (al ser una aplicación de ventana, de otro modo desaparecería sin decir nada).
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        kill_pid(RUNNING_PID.load(Ordering::Relaxed));
        let path = std::path::PathBuf::from(super::sys::home()).join(".brisa").join("crash.log");
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let report = format!("brisa {} · {}\r\n{}\r\n\r\n", env!("CARGO_PKG_VERSION"), super::sys::clock(), info);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            let _ = f.write_all(report.as_bytes());
        }
        let text = format!("brisa se ha cerrado por un error interno.\n\nDetalles guardados en:\n{}", path.display());
        unsafe {
            MessageBoxW(std::ptr::null_mut(), wide(&text).as_ptr(), wide("brisa").as_ptr(), 0x10); // MB_ICONERROR
        }
    }));
}

/// Barra de título clara u oscura según el tema (Windows 11 / 10 20H1+).
fn apply_titlebear(hwnd: H) {
    let dark: i32 = th().dark as i32;
    unsafe { DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const c_void, 4) };
}

/// Ctrl+Shift+T: siguiente tema, guardado en brisa.toml.
fn cycle_theme(st: &State) {
    let t = theme::next();
    let _ = super::config::set_value("theme", t.name);
    unsafe { PostMessageW(st.hwnd as H, WM_APP_THEME, 0, 0) };
}

// ───────────────────────── Arranque ─────────────────────────

pub fn run() {
    install_panic_hook();
    unsafe {
        SetProcessDPIAware();
        let inst = GetModuleHandleW(std::ptr::null());
        let class = wide("brisa");
        let wc = WndClassExW {
            size: std::mem::size_of::<WndClassExW>() as u32,
            style: 0x0001 | 0x0002 | 0x0008, // CS_VREDRAW | CS_HREDRAW | CS_DBLCLKS
            proc_: Some(wndproc),
            cls_extra: 0,
            wnd_extra: 0,
            instance: inst,
            icon: LoadIconW(std::ptr::null_mut(), 32512 as *const u16),
            cursor: LoadCursorW(std::ptr::null_mut(), 32513 as *const u16), // IDC_IBEAM
            background: std::ptr::null_mut(),
            menu_name: std::ptr::null(),
            class_name: class.as_ptr(),
            icon_sm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let screen = GetDC(std::ptr::null_mut());
        let dpi = GetDeviceCaps(screen, 90).max(96); // LOGPIXELSY
        ReleaseDC(std::ptr::null_mut(), screen);
        let scale = |v: i32| v * dpi / 96;

        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("brisa").as_ptr(),
            0x00CF_0000 | 0x1000_0000, // WS_OVERLAPPEDWINDOW | WS_VISIBLE
            0x8000_0000u32 as i32,     // CW_USEDEFAULT
            0x8000_0000u32 as i32,
            scale(1000),
            scale(640),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            inst,
            std::ptr::null_mut(),
        );

        apply_titlebear(hwnd);

        let cfg = super::cfg();
        let font = CreateFontW(
            -scale(cfg.font_size), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0x01 | 0x30,
            wide(&cfg.font).as_ptr(),
        );
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, font);
        let mut sz = Size { cx: 8, cy: 16 };
        let m = wide("M");
        GetTextExtentPoint32W(dc, m.as_ptr(), 1, &mut sz);
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);

        // Tamaño mínimo: marco de la ventana + MIN_COLS x MIN_ROWS celdas.
        let (mut wr, mut cr) = (Rect { left: 0, top: 0, right: 0, bottom: 0 }, Rect { left: 0, top: 0, right: 0, bottom: 0 });
        GetWindowRect(hwnd, &mut wr);
        GetClientRect(hwnd, &mut cr);
        let frame_w = (wr.right - wr.left) - cr.right;
        let frame_h = (wr.bottom - wr.top) - cr.bottom;
        let (cell_w, cell_h, pad) = (sz.cx.max(1), sz.cy.max(1) + scale(4), scale(12));

        let mut app = App::new();
        // Glifos que existen en las fuentes de Windows (Cascadia / Consolas)
        app.g = Glyphs { prompt: "›", ok: "●", err: "●", rule: "─", bar: "▌" };
        let mut blocks = Vec::new();
        if !cfg.warnings.is_empty() {
            blocks.push(Block {
                id: u64::MAX,
                dir: app.ctx_dir.clone(),
                branch: None,
                time: super::sys::clock(),
                cmd: "config".chars().map(|c| (c, "")).collect(),
                lines: cfg.warnings.clone(),
                code: Some(1),
                note: Some("Revisa brisa.tml (escribe `config` para abrirlo)".into()),
                start: Instant::now(),
                dur: Duration::ZERO,
            });
        }
        *STATE.lock().unwrap() = Some(State {
            app,
            blocks,
            next_id: 0,
            running: None,
            hwnd: hwnd as isize,
            font: font as isize,
            cw: cell_w,
            chh: cell_h,
            pad,
            min_w: frame_w + 2 * pad + MIN_COLS * cell_w,
            min_h: frame_h + 2 * pad + MIN_ROWS * cell_h,
            scroll: 0,
            surrogate: None,
            sel: None,
            drag_from: None,
            dragging: false,
            view: View::default(),
            action: None,
        });
        InvalidateRect(hwnd, std::ptr::null(), 0);

        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DeleteObject(font);
    }
}
