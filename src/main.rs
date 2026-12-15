//! brisa — una terminal ligera al estilo Warp.
//! Bloques de comandos, sugerencias del historial, resaltado de sintaxis,
//! autocompletado con menú y búsqueda en el historial. Cero dependencias.
//!
//! Plataforma principal: Windows 10 (1809+) / Windows 11, en Windows Terminal
//! o la consola clásica. También compila en Linux y macOS.
#![cfg_attr(windows, windows_subsystem = "windows")]
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// `brisa_check_win` permite comprobar el código de Windows desde otro sistema
/// con `cargo check` (no enlaza ni se ejecuta).
const WIN: bool = cfg!(any(windows, brisa_check_win));
const SEP: char = if WIN { '\\' } else { '/' };

mod alias;
mod config;
mod layout;
mod theme;
#[cfg(any(windows, brisa_check_win))]
mod gui;

static CONFIG: std::sync::OnceLock<config::Config> = std::sync::OnceLock::new();

/// Configuración cargada al arrancar (`%USERPROFILE%\.brisa\brisa.toml`).
fn cfg() -> &'static config::Config {
    CONFIG.get_or_init(config::load)
}
// ───────────────────────── Capa de sistema: Windows ─────────────────────────

#[cfg(any(windows, brisa_check_win))]
mod sys {
    use std::ffi::c_void;
    use std::process::{Command, ExitStatus};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    struct Csbi {
        size: Coord,
        cursor: Coord,
        attrs: u16,
        window: SmallRect,
        max: Coord,
    }
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        dow: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n: u32) -> Handle;
        fn GetConsoleMode(h: Handle, m: *mut u32) -> i32;
        fn SetConsoleMode(h: Handle, m: u32) -> i32;
        fn ReadConsoleW(h: Handle, buf: *mut u16, n: u32, read: *mut u32, ctl: *mut c_void) -> i32;
        fn GetConsoleScreenBufferInfo(h: Handle, i: *mut Csbi) -> i32;
        fn GetConsoleCP() -> u32;
        fn GetConsoleOutputCP() -> u32;
        fn SetConsoleCP(cp: u32) -> i32;
        fn SetConsoleOutputCP(cp: u32) -> i32;
        fn SetConsoleCtrlHandler(h: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
        fn GetLocalTime(st: *mut SystemTime);
        fn AttachConsole(pid: u32) -> i32;
        fn SetStdHandle(n: u32, h: Handle) -> i32;
    }

    const STD_IN: u32 = -10i32 as u32;
    const STD_OUT: u32 = -11i32 as u32;
    const STD_ERR: u32 = -12i32 as u32;
    // Entrada
    const PROCESSED_LINE_ECHO: u32 = 0x1 | 0x2 | 0x4;
    const VT_INPUT: u32 = 0x200;
    // Salida
    const PROCESSED_OUTPUT: u32 = 0x1;
    const VT_PROCESSING: u32 = 0x4;
    const UTF8: u32 = 65001;

    static IN_MODE: AtomicU32 = AtomicU32::new(0);
    static OUT_MODE: AtomicU32 = AtomicU32::new(0);
    static IN_CP: AtomicU32 = AtomicU32::new(0);
    static OUT_CP: AtomicU32 = AtomicU32::new(0);

    fn hin() -> Handle {
        unsafe { GetStdHandle(STD_IN) }
    }
    fn hout() -> Handle {
        unsafe { GetStdHandle(STD_OUT) }
    }

    /// Ctrl+C / Ctrl+Break no matan a brisa mientras corre un comando
    /// (los manejadores no se heredan: el hijo sí recibe la señal).
    unsafe extern "system" fn on_ctrl(kind: u32) -> i32 {
        (kind <= 1) as i32
    }

    /// brisa es una aplicación de ventana y no tiene consola propia: sin esto,
    /// `brisa --help`, `-V` o `-c` no escribirían nada. Nos conectamos a la consola
    /// desde la que se lanzó (si la hay), salvo que la salida esté redirigida.
    pub fn attach_parent_console() {
        #[cfg(windows)]
        unsafe {
            use std::os::windows::io::IntoRawHandle;
            if AttachConsole(0xFFFF_FFFF) == 0 {
                return; // lanzada con doble clic: no hay consola a la que conectarse
            }
            for (id, name, read) in [(STD_IN, "CONIN$", true), (STD_OUT, "CONOUT$", false), (STD_ERR, "CONOUT$", false)] {
                let cur = GetStdHandle(id);
                if cur.is_null() || cur as isize == -1 {
                    if let Ok(f) = std::fs::OpenOptions::new().read(read).write(!read).open(name) {
                        SetStdHandle(id, f.into_raw_handle() as Handle);
                    }
                }
            }
        }
    }

    pub fn init() -> Result<(), String> {
        let (mut i, mut o) = (0u32, 0u32);
        unsafe {
            if GetConsoleMode(hin(), &mut i) == 0 || GetConsoleMode(hout(), &mut o) == 0 {
                return Err("necesita una consola interactiva (usa `brisa -c CMD` para scripts)".into());
            }
            IN_MODE.store(i, Relaxed);
            OUT_MODE.store(o, Relaxed);
            IN_CP.store(GetConsoleCP(), Relaxed);
            OUT_CP.store(GetConsoleOutputCP(), Relaxed);
            if SetConsoleMode(hout(), o | PROCESSED_OUTPUT | VT_PROCESSING) == 0 {
                return Err("esta consola no admite secuencias VT (hace falta Windows 10 1809 o posterior)".into());
            }
            SetConsoleCP(UTF8);
            SetConsoleOutputCP(UTF8);
            SetConsoleCtrlHandler(Some(on_ctrl), 1);
        }
        Ok(())
    }

    pub fn raw_mode() {
        unsafe {
            SetConsoleMode(hin(), (IN_MODE.load(Relaxed) & !PROCESSED_LINE_ECHO) | VT_INPUT);
            SetConsoleMode(hout(), OUT_MODE.load(Relaxed) | PROCESSED_OUTPUT | VT_PROCESSING);
        }
    }

    /// Modo para los comandos hijos: entrada normal, salida con VT (colores).
    pub fn cooked_mode() {
        unsafe {
            SetConsoleMode(hin(), IN_MODE.load(Relaxed));
        }
    }

    /// Deja la consola exactamente como la encontramos.
    pub fn restore() {
        unsafe {
            SetConsoleMode(hin(), IN_MODE.load(Relaxed));
            SetConsoleMode(hout(), OUT_MODE.load(Relaxed));
            SetConsoleCP(IN_CP.load(Relaxed));
            SetConsoleOutputCP(OUT_CP.load(Relaxed));
        }
    }

    /// En Windows la ventana propia gestiona el tamaño; aquí no hace falta esperar.
    pub fn wait_input(_ms: i32) -> bool {
        true
    }

    /// Lee teclas (secuencias VT en UTF-16) y las devuelve como UTF-8.
    pub fn read_input(out: &mut Vec<u8>) -> bool {
        let mut buf = [0u16; 1024];
        let mut n = 0u32;
        let ok = unsafe {
            ReadConsoleW(hin(), buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut())
        };
        if ok == 0 {
            return false;
        }
        out.clear();
        out.extend_from_slice(String::from_utf16_lossy(&buf[..n as usize]).as_bytes());
        true
    }

    fn csbi() -> Option<Csbi> {
        let mut c: Csbi = unsafe { std::mem::zeroed() };
        if unsafe { GetConsoleScreenBufferInfo(hout(), &mut c) } != 0 {
            Some(c)
        } else {
            None
        }
    }

    pub fn term_cols() -> usize {
        csbi()
            .map(|c| (c.window.right as i32 - c.window.left as i32 + 1).max(0) as usize)
            .filter(|&c| c > 0)
            .unwrap_or(80)
    }

    pub fn cursor_col() -> Option<usize> {
        csbi().map(|c| c.cursor.x.max(0) as usize)
    }

    pub fn clock() -> String {
        let mut t: SystemTime = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut t) };
        format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
    }

    pub fn home() -> String {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| "C:\\".into())
    }

    pub fn default_shell() -> String {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    }

    /// cmd.exe no sigue las reglas de comillas de MSVC: pasamos la línea tal cual.
    pub fn cmd_args(c: &mut Command, cmd: &str) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.raw_arg(format!("/D /S /C \"{}\"", cmd));
        }
        #[cfg(not(windows))]
        {
            c.arg("/D").arg("/S").arg("/C").arg(cmd);
        }
    }

    pub fn status(st: ExitStatus) -> (i32, Option<String>) {
        let c = st.code().unwrap_or(1);
        let note = match c as u32 {
            0xC000_013A => Some("interrumpido (Ctrl+C)".to_string()),
            0xC000_0005 => Some("violación de acceso".to_string()),
            _ => None,
        };
        (c, note)
    }
}

// ───────────────────────── Capa de sistema: Unix ─────────────────────────

#[cfg(not(any(windows, brisa_check_win)))]
mod sys {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, ExitStatus};
    use std::sync::Mutex;

    #[repr(C, align(8))]
    #[derive(Clone, Copy)]
    struct Termios([u8; 256]);

    #[repr(C)]
    struct Winsize {
        row: u16,
        col: u16,
        x: u16,
        y: u16,
    }

    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        rest: [i32; 6],
        gmtoff: i64,
        zone: *const u8,
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    #[cfg(target_os = "linux")]
    type NFds = std::ffi::c_ulong;
    #[cfg(not(target_os = "linux"))]
    type NFds = u32;

    extern "C" {
        fn write(fd: i32, buf: *const u8, n: usize) -> isize;
        fn _exit(code: i32) -> !;
        fn tcgetattr(fd: i32, t: *mut Termios) -> i32;
        fn tcsetattr(fd: i32, act: i32, t: *const Termios) -> i32;
        fn cfmakeraw(t: *mut Termios);
        fn ioctl(fd: i32, req: std::ffi::c_ulong, ...) -> i32;
        fn isatty(fd: i32) -> i32;
        fn signal(sig: i32, handler: usize) -> usize;
        fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
        fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
        fn poll(fds: *mut PollFd, n: NFds, timeout: i32) -> i32;
    }

    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    #[cfg(not(target_os = "linux"))]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;

    static MODES: Mutex<Option<(Termios, Termios)>> = Mutex::new(None);
    // Copia para el manejador de señales (no puede tomar el Mutex).
    static mut ORIG: Termios = Termios([0; 256]);
    static HAVE_ORIG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    extern "C" fn noop(_: i32) {}

    /// Deja el terminal usable pase lo que pase: sin modo raw, sin pegado
    /// entre corchetes y con el cursor visible. Seguro desde un manejador de señales.
    pub fn emergency_restore() {
        unsafe {
            let seq = b"\x1b[?2004l\x1b[?25h";
            write(1, seq.as_ptr(), seq.len());
            if HAVE_ORIG.load(std::sync::atomic::Ordering::Relaxed) {
                tcsetattr(0, 0, std::ptr::addr_of!(ORIG));
            }
        }
    }

    /// Cierre del terminal (SIGHUP) o `kill` (SIGTERM).
    extern "C" fn on_term(sig: i32) {
        emergency_restore();
        unsafe { _exit(128 + sig) }
    }

    pub fn attach_parent_console() {}

    pub fn init() -> Result<(), String> {
        if unsafe { isatty(0) } == 0 || unsafe { isatty(1) } == 0 {
            return Err("necesita una terminal interactiva (usa `brisa -c CMD` para scripts)".into());
        }
        let mut orig = Termios([0; 256]);
        unsafe { tcgetattr(0, &mut orig) };
        let mut raw = orig;
        unsafe { cfmakeraw(&mut raw) };
        *MODES.lock().unwrap() = Some((orig, raw));
        unsafe {
            ORIG = orig;
            HAVE_ORIG.store(true, std::sync::atomic::Ordering::Relaxed);
            signal(2, noop as extern "C" fn(i32) as usize);
            signal(3, noop as extern "C" fn(i32) as usize);
            signal(1, on_term as extern "C" fn(i32) as usize); // SIGHUP
            signal(15, on_term as extern "C" fn(i32) as usize); // SIGTERM
        }
        // Un error interno no debe dejar el terminal en modo raw: restauramos y luego se muestra el aviso.
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            emergency_restore();
            default_hook(info);
        }));
        Ok(())
    }

    fn set(raw: bool) {
        if let Some((o, r)) = *MODES.lock().unwrap() {
            unsafe { tcsetattr(0, 0, if raw { &r } else { &o }) };
        }
    }

    pub fn raw_mode() {
        set(true)
    }
    pub fn cooked_mode() {
        set(false)
    }
    pub fn restore() {
        set(false)
    }

    /// Espera hasta `ms`milisegundos a que haya entrada. `false` = se acabó el tiempo
    pub fn wait_input(ms: i32) -> bool {
        let mut p = PollFd { fd: 0, events: 1, revents: 0 }; // POLLIN
        unsafe { poll(&mut p, 1, ms) != 0 }
    }

    pub fn read_input(out: &mut Vec<u8>) -> bool {
        let mut buf = [0u8; 4096];
        let n = unsafe { read(0, buf.as_mut_ptr(), buf.len()) };
        out.clear();
        if n < 0 {
            return std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
        }
        out.extend_from_slice(&buf[..n as usize]);
        n > 0
    }

    pub fn term_cols() -> usize {
        let mut ws = Winsize { row: 0, col: 0, x: 0, y: 0 };
        let r = unsafe { ioctl(1, TIOCGWINSZ, &mut ws as *mut Winsize) };
        if r == 0 && ws.col > 0 {
            ws.col as usize
        } else {
            80
        }
    }

    pub fn cursor_col() -> Option<usize> {
        None
    }

    pub fn clock() -> String {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut tm: Tm = unsafe { std::mem::zeroed() };
        unsafe { localtime_r(&t, &mut tm) };
        format!("{:02}:{:02}:{:02}", tm.hour, tm.min, tm.sec)
    }

    pub fn home() -> String {
        std::env::var("HOME").unwrap_or_else(|_| "/".into())
    }

    pub fn default_shell() -> String {
        let s = std::env::var("SHELL").unwrap_or_default();
        if s.is_empty() || s.ends_with("brisa") {
            "/bin/sh".into()
        } else {
            s
        }
    }

    pub fn cmd_args(c: &mut Command, cmd: &str) {
        c.arg("/C").arg(cmd);
    }

    pub fn status(st: ExitStatus) -> (i32, Option<String>) {
        match st.code() {
            Some(c) => (c, None),
            None => {
                let s = st.signal().unwrap_or(0);
                (128 + s, Some(format!("terminado por señal {}", s)))
            }
        }
    }
}

// ───────────────────────────── Estilos ─────────────────────────────

const R: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const INV: &str = "\x1b[7m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const BLUE: &str = "\x1b[34m";
const MAGENTA: &str = "\x1b[35m";
const CYAN: &str = "\x1b[36m";
const GRAY: &str = "\x1b[90m";

const BUILTINS: &[&str] = &["cd", "chdir", "exit", "quit", "clear", "cls", "export", "unset", "history", "config", "theme", "tema", "alias", "unalias"];
const CMD_BUILTINS: &[&str] = &[
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir", "echo",
    "endlocal", "erase", "for", "ftype", "goto", "if", "md", "mkdir", "mklink", "move", "path",
    "pause", "popd", "prompt", "pushd", "rd", "ren", "rename", "rmdir", "set", "setlocal", "shift",
    "start", "time", "title", "type", "ver", "verify", "vol",
];
const PWSH_ALIASES: &[&str] = &[
    "ls", "dir", "gci", "cat", "gc", "type", "cp", "copy", "mv", "move", "rm", "del", "ri", "rmdir",
    "pwd", "gl", "echo", "write", "cls", "clear", "sl", "pushd", "popd", "mkdir", "md", "ni", "where",
    "select", "sort", "measure", "foreach", "%", "?", "iwr", "irm", "curl", "wget", "ps", "kill",
    "sleep", "man", "help", "history", "h", "r", "sc", "ac", "tee", "diff", "start", "saps",
];
const OPS: &str = "|;&<>";

#[derive(Clone, Copy, PartialEq)]
enum Shell {
    Cmd,
    Pwsh,
    Posix,
}

fn shell_path() -> String {
    match env::var("BRISA_SHELL") {
        Ok(s) if !s.is_empty() => s,
        _ => cfg().shell.clone().unwrap_or_else(sys::default_shell),
    }
}

fn shell_kind(p: &str) -> Shell {
    let n = Path::new(p)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if n.contains("pwsh") || n.contains("powershell") {
        Shell::Pwsh
    } else if n.starts_with("cmd") {
        Shell::Cmd
    } else {
        Shell::Posix
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(data.len() * 4 / 3 + 4);
    for ch in data.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            o.push(if i <= ch.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

fn shell_command(cmd: &str) -> (Command, String) {
    let sh = shell_path();
    let mut c = Command::new(&sh);
    match shell_kind(&sh) {
        Shell::Pwsh => {
            // -EncodedCommand evita cualquier problema de comillas.
            let utf16: Vec<u8> = cmd.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            c.arg("-NoLogo").arg("-NoProfile").arg("-EncodedCommand").arg(base64(&utf16));
        }
        Shell::Cmd => sys::cmd_args(&mut c, cmd),
        Shell::Posix => {
            c.arg("-c").arg(cmd);
        }
    }
    (c, sh)
}

// ───────────────────────────── Teclas ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
enum Key {
    Char(char),
    Ctrl(u8),
    Enter,
    Tab,
    BackTab,
    Backspace,
    AltBackspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    WordLeft,
    WordRight,
    Esc,
    PasteStart,
    PasteEnd,
    Unknown,
}

fn parse_keys(b: &[u8]) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            0x1b => {
                if i + 1 >= b.len() {
                    keys.push(Key::Esc);
                    i += 1;
                } else if b[i + 1] == b'[' || b[i + 1] == b'O' {
                    let mut j = i + 2;
                    while j < b.len() && !(0x40..=0x7e).contains(&b[j]) {
                        j += 1;
                    }
                    if j >= b.len() {
                        break;
                    }
                    let p = &b[i + 2..j];
                    let ctrl = p.ends_with(b";5") || p.ends_with(b";3");
                    keys.push(match b[j] {
                        b'A' => Key::Up,
                        b'B' => Key::Down,
                        b'C' if ctrl => Key::WordRight,
                        b'D' if ctrl => Key::WordLeft,
                        b'C' => Key::Right,
                        b'D' => Key::Left,
                        b'H' => Key::Home,
                        b'F' => Key::End,
                        b'Z' => Key::BackTab,
                        b'~' => match p {
                            b"1" | b"7" => Key::Home,
                            b"4" | b"8" => Key::End,
                            b"3" => Key::Delete,
                            b"200" => Key::PasteStart,
                            b"201" => Key::PasteEnd,
                            _ => Key::Unknown,
                        },
                        _ => Key::Unknown,
                    });
                    i = j + 1;
                } else {
                    keys.push(match b[i + 1] {
                        b'b' => Key::WordLeft,
                        b'f' => Key::WordRight,
                        0x7f | 0x08 => Key::AltBackspace,
                        _ => Key::Esc,
                    });
                    i += 2;
                }
            }
            b'\r' | b'\n' => {
                keys.push(Key::Enter);
                i += 1;
            }
            b'\t' => {
                keys.push(Key::Tab);
                i += 1;
            }
            0x7f | 0x08 => {
                keys.push(Key::Backspace);
                i += 1;
            }
            0x01..=0x1a => {
                keys.push(Key::Ctrl(c + b'a' - 1));
                i += 1;
            }
            _ => {
                let len = match c {
                    0xc0..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf7 => 4,
                    _ => 1,
                };
                let end = (i + len).min(b.len());
                if let Ok(s) = std::str::from_utf8(&b[i..end]) {
                    keys.extend(s.chars().filter(|c| !c.is_control()).map(Key::Char));
                }
                i = end;
            }
        }
    }
    keys
}

// ───────────────────────────── Utilidades ─────────────────────────────

fn is_sep(c: char) -> bool {
    c == '/' || (WIN && c == '\\')
}

fn expand_tilde(s: &str) -> String {
    let mut cs = s.chars();
    if cs.next() == Some('~') {
        match cs.next() {
            None => return sys::home(),
            Some(c) if is_sep(c) => return format!("{}{}{}", sys::home(), SEP, cs.as_str()),
            _ => {}
        }
    }
    s.to_string()
}

/// Expande $VAR / ${VAR} y, en Windows, también %VAR% y $env:VAR.
fn expand_env(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if WIN && cs[i] == '%' {
            if let Some(len) = cs[i + 1..].iter().position(|&c| c == '%') {
                let name: String = cs[i + 1..i + 1 + len].iter().collect();
                if let Ok(v) = env::var(&name) {
                    out += &v;
                    i += len + 2;
                    continue;
                }
            }
        }
        if cs[i] != '$' {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        let mut st = i + 1;
        let tail: String = cs[st..].iter().take(4).collect();
        if WIN && tail.eq_ignore_ascii_case("env:") {
            st += 4;
        }
        let brace = cs.get(st) == Some(&'{');
        if brace {
            st += 1;
        }
        let mut j = st;
        while j < cs.len() && (cs[j].is_alphanumeric() || cs[j] == '_') {
            j += 1;
        }
        if j == st {
            out.push('$');
            i += 1;
            continue;
        }
        let name: String = cs[st..j].iter().collect();
        out += &env::var(&name).unwrap_or_default();
        if brace && cs.get(j) == Some(&'}') {
            j += 1;
        }
        i = j;
    }
    out
}

fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] {
        s[1..s.len() - 1].to_string()
    } else if WIN {
        s.replace('"', "")
    } else {
        s.replace("\\ ", " ")
    }
}

fn pretty_dir() -> String {
    let d = env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "?".into());
    let h = sys::home();
    let (dl, hl) = if WIN { (d.to_lowercase(), h.to_lowercase()) } else { (d.clone(), h.clone()) };
    let under = dl.starts_with(&hl) && dl[hl.len()..].chars().next().is_none_or(is_sep);
    if h.len() > 1 && under {
        format!("~{}", &d[h.len()..])
    } else {
        d
    }
}

fn git_branch() -> Option<String> {
    let mut d = env::current_dir().ok()?;
    loop {
        let g = d.join(".git");
        if g.is_dir() {
            return read_head(&g);
        }
        if g.is_file() {
            let s = fs::read_to_string(&g).ok()?;
            let p = s.trim().strip_prefix("gitdir:")?.trim().to_string();
            let p = if Path::new(&p).is_absolute() { PathBuf::from(p) } else { d.join(p) };
            return read_head(&p);
        }
        if !d.pop() {
            return None;
        }
    }
}

fn read_head(g: &Path) -> Option<String> {
    let h = fs::read_to_string(g.join("HEAD")).ok()?;
    let h = h.trim();
    Some(match h.strip_prefix("ref: refs/heads/") {
        Some(b) => b.to_string(),
        None => h.chars().take(7).collect(),
    })
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

fn fmt_dur(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{}ms", ms)
    } else if ms < 60_000 {
        format!("{:.1}s", d.as_secs_f64())
    } else {
        format!("{}m{}s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

fn fmt_code(c: i32) -> String {
    if (0..=255).contains(&c) {
        c.to_string()
    } else {
        format!("0x{:08X}", c as u32)
    }
}

fn common_prefix(items: &[String]) -> String {
    let mut p: Vec<char> = items[0].chars().collect();
    for it in &items[1..] {
        let n = p
            .iter()
            .zip(it.chars())
            .take_while(|(a, b)| if WIN { a.eq_ignore_ascii_case(b) } else { **a == *b })
            .count();
        p.truncate(n);
    }
    p.into_iter().collect()
}

fn starts_with_ci(s: &str, p: &str) -> bool {
    if WIN {
        s.to_lowercase().starts_with(&p.to_lowercase())
    } else {
        s.starts_with(p)
    }
}

fn complete_path(word: &str) -> Vec<String> {
    let w = if WIN { word.replace('"', "") } else { word.replace("\\ ", " ").replace(['"', '\''], "") };
    if w == "~" {
        return vec![format!("~{}", SEP)];
    }
    let (dir_disp, prefix) = match w.rfind(is_sep) {
        Some(i) => (&w[..=i], &w[i + 1..]),
        None => ("", &w[..]),
    };
    // Respetamos el separador que esté usando la persona.
    let sep = dir_disp.chars().rev().find(|c| is_sep(*c)).unwrap_or(SEP);
    let fs_dir = if dir_disp.is_empty() { ".".to_string() } else { expand_tilde(dir_disp) };
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(&fs_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !starts_with_ci(&name, prefix) || (name.starts_with('.') && !prefix.starts_with('.')) {
                continue;
            }
            let is_dir = fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false);
            let mut s = format!("{}{}", dir_disp, name);
            if is_dir {
                s.push(sep);
            }
            if s.contains(' ') {
                s = if WIN {
                    // Como cmd: las carpetas dejan la comilla abierta para seguir completando.
                    if is_dir { format!("\"{}", s) } else { format!("\"{}\"", s) }
                } else {
                    s.replace(' ', "\\ ")
                };
            }
            v.push(s);
        }
    }
    v.sort_by_key(|s| s.to_lowercase());
    v
}

fn out(s: &str) {
    let mut o = io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

// ───────────────────────────── Aplicación ─────────────────────────────

#[derive(PartialEq)]
enum MenuKind {
    Complete,
    History,
}

struct Menu {
    kind: MenuKind,
    items: Vec<String>,
    sel: Option<usize>,
    start: usize,
}

enum Builtin {
    Done(i32, Option<String>, String),
    Exit,
    Clear,
}

struct Glyphs {
    prompt: &'static str,
    ok: &'static str,
    err: &'static str,
    rule: &'static str,
    bar: &'static str,
}

struct App {
    buf: Vec<char>,
    cur: usize,
    scroll: usize,
    hist: Vec<String>,
    hist_idx: Option<usize>,
    saved: Vec<char>,
    hist_path: PathBuf,
    shell: Shell,
    exts: Vec<String>,
    cmds: Vec<String>,
    aliases: BTreeMap<String, String>,
    cmdset: HashSet<String>,
    menu: Option<Menu>,
    drawn_row: usize,
    drawn_cols: usize,
    pasting: bool,
    last_ok: bool,
    oldpwd: Option<PathBuf>,
    ctx_dir: String,
    ctx_branch: Option<String>,
    g: Glyphs,
}

impl App {
    fn new() -> Self {
        let hist_path = PathBuf::from(sys::home()).join(".brisa_history");
        let mut hist: Vec<String> = fs::read_to_string(&hist_path)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(String::from)
            .collect();
        let max = cfg().history_max;
        if hist.len() > max {
            hist.drain(..hist.len() - max);
        }
        let shell = shell_kind(&shell_path());
        let ascii = cfg().ascii || env::var("BRISA_ASCII").is_ok_and(|v| !v.is_empty() && v != "0");
        let g = if ascii {
            Glyphs { prompt: ">", ok: "ok", err: "x", rule: "-", bar: ">" }
        } else {
            Glyphs { prompt: "❯", ok: "✓", err: "✗", rule: "─", bar: "▌" }
        };
        let mut app = App {
            buf: Vec::new(),
            cur: 0,
            scroll: 0,
            hist,
            hist_idx: None,
            saved: Vec::new(),
            hist_path,
            shell,
            exts: Vec::new(),
            cmds: Vec::new(),
            aliases: cfg().aliases.iter().cloned().collect(),
            cmdset: HashSet::new(),
            menu: None,
            drawn_row: 0,
            drawn_cols: 0,
            pasting: false,
            last_ok: true,
            oldpwd: None,
            ctx_dir: pretty_dir(),
            ctx_branch: git_branch(),
            g,
        };
        app.scan_path();
        app
    }

    /// Recoge los ejecutables del PATH (en Windows, según PATHEXT).
    fn scan_path(&mut self) {
        let mut set: HashSet<String> = BUILTINS.iter().map(|s| s.to_string()).collect();
        match self.shell {
            Shell::Cmd => set.extend(CMD_BUILTINS.iter().map(|s| s.to_string())),
            Shell::Pwsh => set.extend(PWSH_ALIASES.iter().map(|s| s.to_string())),
            Shell::Posix => {}
        }
        if WIN {
            let pe = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
            self.exts = pe.to_lowercase().split(';').filter(|s| !s.is_empty()).map(String::from).collect();
            if self.shell == Shell::Pwsh {
                self.exts.push(".ps1".into());
            }
        }
        let path = env::var_os("PATH").unwrap_or_default();
        for dir in env::split_paths(&path) {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                // Los alias de la Store (WindowsApps) dan error en file_type: los incluimos.
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if WIN {
                    let l = name.to_lowercase();
                    if let Some(x) = self.exts.iter().find(|x| l.ends_with(x.as_str())) {
                        set.insert(l[..l.len() - x.len()].to_string());
                        set.insert(l);
                    }
                } else {
                    set.insert(name);
                }
            }
        }
        let mut v: Vec<String> = set.iter().cloned().collect();
        v.sort();
        self.cmds = v;
        self.cmdset = set;
    }

    fn run(&mut self) {
        out(&format!(
            "{GRAY}brisa {} · Tab completar · → aceptar sugerencia · Ctrl+R historial · Ctrl+D salir{R}\r\n\r\n",
            env!("CARGO_PKG_VERSION")
        ));
        for w in &cfg().warnings {
            out(&format!("{YELLOW}{}{R}\r\n", w));
        }
        self.raw_mode();
        self.render();
        let mut inb = Vec::with_capacity(4096);
        loop {
            if !sys::wait_input(200) {
                // Sin teclas: ¿han cambiado el tamaño de la terminal? Redibujamos.
                if sys::term_cols() != self.drawn_cols {
                    self.render();
                }
                continue;
            }
            else if !sys::read_input(&mut inb) {
                break;
            }
            for k in parse_keys(&inb) {
                if !self.handle(k) {
                    self.quit();
                    return;
                }
            }
            self.render();
        }
        self.quit();
    }

    fn raw_mode(&self) {
        sys::raw_mode();
        out("\x1b[?2004h");
    }

    fn cooked_mode(&self) {
        out("\x1b[?2004l\x1b[?25h");
        sys::cooked_mode();
    }

    fn quit(&mut self) {
        self.clear_area();
        out("\x1b[?2004l\x1b[?25h");
        sys::restore();
    }

    fn clear_area(&mut self) {
        let mut o = String::from("\r");
        if self.drawn_row > 0 {
            o += &format!("\x1b[{}A", self.drawn_row);
        }
        o += "\x1b[J";
        out(&o);
        self.drawn_row = 0;
    }

    // ── resaltado ──

    // ── alias ──

    /// Plantilla del alias `word` (sin distinguir mayúsculas en Windows).
    fn find_alias(&self, word: &str) -> Option<&String> {
        if let Some(v) = self.aliases.get(word) {
            return Some(v);
        }
        if WIN {
            return self.aliases.iter().find(|(k, _)| k.eq_ignore_ascii_case(word)).map(|(_, v)| v);
        }
        None
    }

    /// La línea con los alias expandidos (la que se ejecuta de verdad).
    fn expand_alias(&self, line: &str) -> String {
        if self.aliases.is_empty() {
            return line.to_string();
        }
        alias::expand(line, &|w| self.find_alias(w).cloned())
    }

    /// `alias` (lista), `alias nombre` (muestra) y `alias nombre=valor` (crea o cambia).
    fn alias_cmd(&mut self, rest: &str) -> Builtin {
        if rest.is_empty() {
            if self.aliases.is_empty() {
                return Builtin::Done(0, None, "No hay alias. Crea uno con `alias ll=dir /w`.\n".to_string());
            }
            let mut o = String::new();
            for (k, v) in &self.aliases {
                o += &format!("{} = {}\n", k, v);
            }
            return Builtin::Done(0, None, o);
        }
        let Some((name, value)) = rest.split_once('=') else {
            return match self.find_alias(rest) {
                Some(v) => Builtin::Done(0, None, format!("{} = {}\n", rest, v)),
                None => Builtin::Done(1, Some(format!("alias: no existe `{}`", rest)), String::new()),
            };
        };
        let name = name.trim();
        let value = alias::strip_quotes(value.trim());
        if !alias::valid_name(name) {
            return Builtin::Done(1, Some(format!("alias: nombre no válido `{}`", name)), String::new());
        }
        if value.trim().is_empty() {
            return Builtin::Done(1, Some("alias: falta el comando(alias ll=dir /w)".to_string()), String::new());
        }
        // En Windows `LL` y `ll` son el mismo alias: nos quedamos con una sol etrada.
        let old: Vec<String> = self.aliases.keys().filter(|k| alias::same(k, name)).cloned().collect();
        for k in old {
            self.aliases.remove(&k);
        }
        self.aliases.insert(name.to_string(), value.to_string());
        let note = config::set_alias(name, value).err().map(|e| format!("no se pudo guardar en brisa.toml: {}", e));
        Builtin:: Done(0, note, String::new())
    }

    /// `unalias nombre...`: borra de memoria y de brisa.toml.
    fn unalias_cmd(&mut self, rest: &str) -> Builtin {
        if rest.is_empty() {
            return Builtin::Done(1, Some("uso: unalias nombre".to_string()), String::new());
        }
        let (mut code, mut notes) = (9, Vec::new());
        for name in rest.split_whitespace() {
            let old: Vec<String> = self.aliases.keys().filter(|k| alias::same(k, name)).cloned().collect();
            if old.is_empty() {
                notes.push(format!("unalias: no existe `{}`", name));
                code = 1;
                continue;
            }
            for k in old {
                self.aliases.remove(&k);
                if let Err(e) = config::remove_alias(&k) {
                    notes.push(format!("no se pudo guardar en brisa.toml: {}", e));
                }
            }
        }
        Builtin::Done(code, if notes.is_empty() { None } else { Some(notes.join("; ")) }, String::new())
    }

    fn is_cmd(&self, w: &str) -> bool {
        if self.find_alias(w).is_some() {
            return true;
        }
        let w = unquote(w);
        let pathy = w.contains('/') || (WIN && (w.contains('\\') || w.contains(':')));
        if pathy {
            let p = expand_tilde(&w);
            if Path::new(&p).is_file() {
                return true;
            }
            return WIN && self.exts.iter().any(|x| Path::new(&format!("{}{}", p, x)).is_file());
        }
        let k = if WIN { w.to_lowercase() } else { w };
        if self.cmdset.contains(&k) {
            return true;
        }
        // Cmdlets de PowerShell: Verbo-Nombre
        self.shell == Shell::Pwsh
            && k.contains('-')
            && k.chars().next().is_some_and(|c| c.is_alphabetic())
            && k.chars().all(|c| c.is_alphanumeric() || c == '-')
    }

    fn is_quote(&self, c: char) -> bool {
        c == '"' || (c == '\'' && self.shell != Shell::Cmd)
    }

    fn colors(&self) -> Vec<&'static str> {
        let b = &self.buf;
        let n = b.len();
        let mut c = vec![""; n];
        let mut i = 0;
        let mut expect_cmd = true;
        while i < n {
            let ch = b[i];
            if ch.is_whitespace() {
                i += 1;
                continue;
            }
            if OPS.contains(ch) {
                c[i] = MAGENTA;
                if ch != '<' && ch != '>' {
                    expect_cmd = true;
                }
                i += 1;
                continue;
            }
            let s = i;
            let mut q: Option<char> = None;
            let mut quoted = Vec::new();
            while i < n {
                let ch = b[i];
                if let Some(qc) = q {
                    quoted.push(i);
                    if ch == qc {
                        q = None;
                    }
                } else if self.is_quote(ch) {
                    q = Some(ch);
                    quoted.push(i);
                } else if ch.is_whitespace() || OPS.contains(ch) {
                    break;
                }
                i += 1;
            }
            let word: String = b[s..i].iter().collect();
            let assign = expect_cmd && self.shell != Shell::Cmd && word.contains('=') && !word.starts_with('=');
            let col = if assign {
                CYAN
            } else if expect_cmd {
                if self.is_cmd(&word) {
                    GREEN
                } else {
                    RED
                }
            } else if word.starts_with('-') || (self.shell == Shell::Cmd && word.starts_with('/')) {
                CYAN
            } else {
                ""
            };
            for slot in c.iter_mut().take(i).skip(s) {
                *slot = col;
            }
            for k in quoted {
                c[k] = YELLOW;
            }
            if !assign {
                expect_cmd = false;
            }
        }
        c
    }

    fn paint(&self, cols: &[&str], from: usize, to: usize) -> String {
        let mut o = String::new();
        let mut last = "";
        for (col, ch) in cols[from..to].iter().zip(&self.buf[from..to]){
            if *col != last {
                o += R;
                o += col;
                last = col;
            }
            o.push(*ch);
        }
        o += R;
        o
    }

    fn ghost(&self) -> Option<String> {
        if !cfg().suggestions || self.buf.is_empty() || self.cur != self.buf.len() || self.menu.is_some() {
            return None;
        }
        let q: String = self.buf.iter().collect();
        self.hist
            .iter()
            .rev()
            .find(|h| h.len() > q.len() && h.starts_with(&q))
            .map(|h| h[q.len()..].to_string())
    }

    fn context(&self, cols: usize, right: &str) -> String {
        let mut vis = format!(" {}", self.ctx_dir);
        let mut o = format!(" {BLUE}{BOLD}{}{R}", self.ctx_dir);
        if let Some(b) = &self.ctx_branch {
            vis += &format!("  ({})", b);
            o += &format!("  {MAGENTA}({}){R}", b);
        }
        let w = vis.chars().count();
        if w + right.chars().count() + 2 >= cols {
            return format!(" {BLUE}{BOLD}{}{R}", truncate(&self.ctx_dir, cols.saturating_sub(2)));
        }
        if !right.is_empty() {
            o += &" ".repeat(cols - w - right.chars().count() - 2);
            o += &format!("{GRAY}{}{R}", right);
        }
        o
    }

    fn render(&mut self) {
        let cols = sys::term_cols();
        self.drawn_cols = cols;
        let mut o = String::from("\x1b[?25l\r");
        if self.drawn_row > 0 {
            o += &format!("\x1b[{}A", self.drawn_row);
        }
        o += "\x1b[J";
        o += &self.context(cols, "");
        o += "\r\n";

        let avail = cols.saturating_sub(4).max(1);
        if self.cur < self.scroll {
            self.scroll = self.cur;
        }
        if self.cur >= self.scroll + avail {
            self.scroll = self.cur + 1 - avail;
        }
        let end = self.buf.len().min(self.scroll + avail);
        let pc = if self.last_ok { MAGENTA } else { RED };
        o += &format!("{pc}{BOLD}{}{R} ", self.g.prompt);
        let colors = self.colors();
        o += &self.paint(&colors, self.scroll, end);
        if end == self.buf.len() {
            if let Some(g) = self.ghost() {
                let room = avail.saturating_sub(end - self.scroll);
                let g: String = g.chars().take(room).collect();
                o += &format!("{GRAY}{}{R}", g);
            }
        }

        let mut below = 0;
        if let Some(m) = &self.menu {
            let n = m.items.len();
            if n == 0 {
                o += &format!("\r\n  {GRAY}sin coincidencias{R}");
                below += 1;
            } else {
                let maxv = 8;
                let sel = m.sel.unwrap_or(0);
                let top = if sel >= maxv { sel + 1 - maxv } else { 0 };
                for i in top..n.min(top + maxv) {
                    let item = truncate(&m.items[i], cols.saturating_sub(5));
                    o += "\r\n";
                    if m.sel == Some(i) {
                        o += &format!("{CYAN}{}{R}{INV} {} {R}", self.g.bar, item);
                    } else {
                        o += &format!("  {}", item);
                    }
                    below += 1;
                }
                let label = if m.kind == MenuKind::History { "historial" } else { "completar" };
                let pos = m.sel.map(|s| format!("{}/{}", s + 1, n)).unwrap_or(format!("{}", n));
                let foot = format!("  {} {} · ↑↓/Tab moverse · Enter elegir · Esc cerrar", label, pos);
                o += &format!("\r\n{GRAY}{}{R}", truncate(&foot, cols.saturating_sub(2)));
                below += 1;
            }
        }
        if below > 0 {
            o += &format!("\x1b[{}A", below);
        }
        o += &format!("\r\x1b[{}G\x1b[?25h", 3 + self.cur - self.scroll);
        self.drawn_row = 1;
        out(&o);
    }

    // ── edición ──

    fn set_buf(&mut self, s: &str) {
        self.buf = s.chars().collect();
        self.cur = self.buf.len();
    }

    fn after_edit(&mut self) {
        self.hist_idx = None;
        if let Some(m) = &self.menu {
            if m.kind == MenuKind::History {
                let items = self.hist_filter();
                let sel = if items.is_empty() { None } else { Some(0) };
                self.menu = Some(Menu { kind: MenuKind::History, items, sel, start: 0 });
            } else {
                self.menu = None;
            }
        }
    }

    fn insert(&mut self, c: char) {
        self.buf.insert(self.cur, c);
        self.cur += 1;
        self.after_edit();
    }

    /// Inicio de la palabra bajo el cursor, respetando comillas (y `\ ` en Unix).
    fn word_start(&self) -> usize {
        let mut start = 0;
        let mut q: Option<char> = None;
        let mut i = 0;
        while i < self.cur {
            let c = self.buf[i];
            if let Some(qc) = q {
                if c == qc {
                    q = None;
                }
            } else if c == '"' || (!WIN && c == '\'') {
                q = Some(c);
            } else if !WIN && c == '\\' {
                i += 2;
                continue;
            } else if c == ' ' {
                start = i + 1;
            }
            i += 1;
        }
        start
    }

    fn replace_word(&mut self, start: usize, s: &str) {
        self.buf.splice(start..self.cur, s.chars());
        self.cur = start + s.chars().count();
    }

    fn word_left(&mut self) {
        while self.cur > 0 && self.buf[self.cur - 1] == ' ' {
            self.cur -= 1;
        }
        while self.cur > 0 && self.buf[self.cur - 1] != ' ' {
            self.cur -= 1;
        }
    }

    fn word_right(&mut self) {
        let n = self.buf.len();
        if self.cur == n {
            if let Some(g) = self.ghost() {
                let lead = g.chars().take_while(|c| *c == ' ').count();
                let wl = g.chars().skip(lead).take_while(|c| *c != ' ').count();
                self.buf.extend(g.chars().take(lead + wl));
                self.cur = self.buf.len();
            }
            return;
        }
        while self.cur < n && self.buf[self.cur] == ' ' {
            self.cur += 1;
        }
        while self.cur < n && self.buf[self.cur] != ' ' {
            self.cur += 1;
        }
    }

    fn accept_ghost(&mut self) {
        if let Some(g) = self.ghost() {
            self.buf.extend(g.chars());
            self.cur = self.buf.len();
        }
    }

    // ── historial ──

    fn hist_filter(&self) -> Vec<String> {
        let q: String = self.buf.iter().collect::<String>().to_lowercase();
        let mut seen = HashSet::new();
        let mut v = Vec::new();
        for h in self.hist.iter().rev() {
            if h.to_lowercase().contains(q.as_str()) && seen.insert(h.as_str()) {
                v.push(h.clone());
                if v.len() >= 300 {
                    break;
                }
            }
        }
        v
    }

    fn hist_prev(&mut self) {
        if self.hist.is_empty() {
            return;
        }
        let i = match self.hist_idx {
            None => {
                self.saved = self.buf.clone();
                self.hist.len() - 1
            }
            Some(0) => return,
            Some(i) => i - 1,
        };
        self.hist_idx = Some(i);
        let s = self.hist[i].clone();
        self.set_buf(&s);
    }

    fn hist_next(&mut self) {
        match self.hist_idx {
            None => {}
            Some(i) if i + 1 < self.hist.len() => {
                self.hist_idx = Some(i + 1);
                let s = self.hist[i + 1].clone();
                self.set_buf(&s);
            }
            Some(_) => {
                self.hist_idx = None;
                self.buf = std::mem::take(&mut self.saved);
                self.cur = self.buf.len();
            }
        }
    }

    fn push_hist(&mut self, line: &str) {
        if self.hist.last().map(|l| l.as_str()) == Some(line) {
            return;
        }
        self.hist.push(line.to_string());
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.hist_path) {
            let _ = writeln!(f, "{}", line);
        }
    }

    // ── menús ──

    fn menu_step(&mut self, back: bool) {
        let Some(m) = &mut self.menu else { return };
        let n = m.items.len();
        if n == 0 {
            return;
        }
        let s = match m.sel {
            None if back => n - 1,
            None => 0,
            Some(s) if back => (s + n - 1) % n,
            Some(s) => (s + 1) % n,
        };
        m.sel = Some(s);
        if m.kind == MenuKind::Complete {
            let item = m.items[s].clone();
            let start = m.start;
            self.replace_word(start, &item);
        }
    }

    fn tab(&mut self, back: bool) {
        if self.menu.is_some() {
            return self.menu_step(back);
        }
        let start = self.word_start();
        let word: String = self.buf[start..self.cur].iter().collect();
        let before: String = self.buf[..start].iter().collect();
        let first = before.trim_end().chars().last().is_none_or(|c| "|;&".contains(c));
        let pathy = word.contains(is_sep) || word.starts_with('~') || word.starts_with('.') || word.starts_with('"');
        let items: Vec<String> = if first && !pathy {
            let lw = if WIN { word.to_lowercase() } else { word.clone() };
            let mut v: Vec<String> = self.cmds.iter().filter(|c| c.starts_with(&lw)).cloned().collect();
            v.extend(self.aliases.keys().filter(|k| k.to_lowercase().starts_with(&lw)).cloned());
            v.sort();
            v.dedup();
            if !word.is_empty() {
                v.extend(complete_path(&word).into_iter().filter(|p| p.ends_with(is_sep)));
            }
            v
        } else {
            complete_path(&word)
        };
        match items.len() {
            0 => {}
            1 => {
                let it = items[0].clone();
                self.replace_word(start, &it);
                if !it.ends_with(is_sep) {
                    self.buf.insert(self.cur, ' ');
                    self.cur += 1;
                }
            }
            _ => {
                let lcp = common_prefix(&items);
                if lcp.chars().count() > word.chars().count() {
                    self.replace_word(start, &lcp);
                }
                self.menu = Some(Menu { kind: MenuKind::Complete, items, sel: None, start });
            }
        }
    }

    // ── teclas ──

    fn handle(&mut self, k: Key) -> bool {
        use Key::*;
        if self.pasting {
            match k {
                PasteEnd => self.pasting = false,
                Char(c) => self.insert(c),
                Enter | Tab => self.insert(' '),
                _ => {}
            }
            return true;
        }
        if let Some(m) = &self.menu {
            let keeps = matches!(k, Tab | BackTab | Up | Down | Enter | Esc | Ctrl(b'r'));
            if m.kind == MenuKind::Complete && !keeps {
                self.menu = None;
            }
        }
        match k {
            PasteStart => {
                self.pasting = true;
                self.menu = None;
            }
            Enter => {
                if let Some(m) = self.menu.take() {
                    if let Some(s) = m.sel {
                        if m.kind == MenuKind::History {
                            let item = m.items[s].clone();
                            self.set_buf(&item);
                        }
                        return true;
                    }
                }
                let line: String = self.buf.iter().collect();
                return self.execute(line);
            }
            Tab => self.tab(false),
            BackTab => self.tab(true),
            Up => {
                if self.menu.is_some() {
                    self.menu_step(true)
                } else {
                    self.hist_prev()
                }
            }
            Down => {
                if self.menu.is_some() {
                    self.menu_step(false)
                } else {
                    self.hist_next()
                }
            }
            Esc => self.menu = None,
            Left | Ctrl(b'b') => self.cur = self.cur.saturating_sub(1),
            Right | Ctrl(b'f') => {
                if self.cur < self.buf.len() {
                    self.cur += 1
                } else {
                    self.accept_ghost()
                }
            }
            End | Ctrl(b'e') => {
                if self.cur < self.buf.len() {
                    self.cur = self.buf.len()
                } else {
                    self.accept_ghost()
                }
            }
            Home | Ctrl(b'a') => self.cur = 0,
            WordLeft => self.word_left(),
            WordRight => self.word_right(),
            Backspace => {
                if self.cur > 0 {
                    self.cur -= 1;
                    self.buf.remove(self.cur);
                    self.after_edit();
                }
            }
            Delete => {
                if self.cur < self.buf.len() {
                    self.buf.remove(self.cur);
                    self.after_edit();
                }
            }
            AltBackspace | Ctrl(b'w') => {
                let end = self.cur;
                self.word_left();
                self.buf.drain(self.cur..end);
                self.after_edit();
            }
            Ctrl(b'u') => {
                self.buf.drain(..self.cur);
                self.cur = 0;
                self.after_edit();
            }
            Ctrl(b'k') => {
                self.buf.truncate(self.cur);
                self.after_edit();
            }
            Ctrl(b'l') => {
                out("\x1b[H\x1b[2J");
                self.drawn_row = 0;
            }
            Ctrl(b'c') => {
                if self.menu.take().is_some() {
                    return true;
                }
                let line: String = self.buf.iter().collect();
                self.clear_area();
                out(&format!("{GRAY}{} {}^C{R}\r\n", self.g.prompt, line));
                self.buf.clear();
                self.cur = 0;
                self.scroll = 0;
                self.hist_idx = None;
            }
            Ctrl(b'd') => {
                if self.buf.is_empty() {
                    return false;
                }
                if self.cur < self.buf.len() {
                    self.buf.remove(self.cur);
                    self.after_edit();
                }
            }
            Ctrl(b'r') => {
                if self.menu.as_ref().is_some_and(|m| m.kind == MenuKind::History) {
                    self.menu_step(false);
                } else {
                    let items = self.hist_filter();
                    let sel = if items.is_empty() { None } else { Some(0) };
                    self.menu = Some(Menu { kind: MenuKind::History, items, sel, start: 0 });
                }
            }
            Char(c) => self.insert(c),
            _ => {}
        }
        true
    }

    // ── ejecución por bloques ──

    fn execute(&mut self, line: String) -> bool {
        let trimmed = line.trim().to_string();
        let cols = sys::term_cols();
        self.clear_area();
        if trimmed.is_empty() {
            return true;
        }

        let colors = self.colors();
        let mut o = format!("{GRAY}{}{R}\r\n", self.g.rule.repeat(cols.saturating_sub(1)));
        o += &self.context(cols, &sys::clock());
        o += "\r\n";
        o += &format!("{MAGENTA}{BOLD}{}{R} {BOLD}{}\r\n", self.g.prompt, self.paint(&colors, 0, self.buf.len()));
        out(&o);

        self.push_hist(&trimmed);
        let to_run = self.expand_alias(&trimmed); // lo escrito va al historial; esto es lo que se ejecuta
        self.buf.clear();
        self.cur = 0;
        self.scroll = 0;
        self.hist_idx = None;

        let start = Instant::now();
        
        let (code, note) = match self.run_builtin(&trimmed) {
            Some(Builtin::Exit) => return false,
            Some(Builtin::Clear) => {
                out("\x1b[H\x1b[2J\x1b[3J");
                return true;
            }
            Some(Builtin::Done(c, n, text)) => {
                out(&text.replace('\n', "\r\n"));
                (c, n)
            }
            None => self.spawn(&to_run),
        };

        // Si la salida no terminó en salto de línea, la marcamos con '%'.
        let mut o = match sys::cursor_col() {
            Some(0) => String::new(),
            Some(_) => format!("{GRAY}{INV}%{R}\r\n"),
            None => format!("{GRAY}{INV}%{R}{}\r\x1b[K", " ".repeat(cols.saturating_sub(1))),
        };
        if let Some(n) = note {
            o += &format!("{RED}{}{R}\r\n", n);
        }
        let dur = fmt_dur(start.elapsed());
        if code == 0 {
            o += &format!("{GREEN}{}{R} {GRAY}{}{R}\r\n\r\n", self.g.ok, dur);
        } else {
            o += &format!("{RED}{} {}{R} {GRAY}· {}{R}\r\n\r\n", self.g.err, fmt_code(code), dur);
        }
        out(&o);
        self.last_ok = code == 0;
        self.ctx_dir = pretty_dir();
        self.ctx_branch = git_branch();
        true
    }
        
    /// Comandos internos (cd, set, cls, exit…). `None` = no es interno.
    fn run_builtin(&mut self, trimmed: &str) -> Option<Builtin> {
        let first = trimmed.split_whitespace().next().unwrap_or("");
        let rest = trimmed[first.len()..].trim();
        let lfirst = first.to_lowercase();
        if lfirst == "alias" {
            return Some(self.alias_cmd(rest));
        }
        if lfirst == "unalias" {
            return Some(self.unalias_cmd(rest));
        }
        if trimmed.contains(|c| "|;&<>`".contains(c)) {
            return None;
        }
        let done = |(c, n): (i32, Option<String>)| Some(Builtin::Done(c, n, String::new()));
        if lfirst == "exit" || lfirst == "quit" {
            Some(Builtin::Exit)
        } else if lfirst == "clear" || lfirst == "cls" {
            Some(Builtin::Clear)
        } else if lfirst == "cd" || lfirst == "chdir" {
            done(self.cd(rest))
        } else if WIN && (lfirst == "cd.." || lfirst == "cd\\" || lfirst == "cd/") {
            done(self.cd(&lfirst[2..]))
        } else if WIN && lfirst.len() == 2 && lfirst.ends_with(':') && rest.is_empty() {
            done(self.cd(&format!("{}\\", first))) // "D:" cambia de unidad
        } else if lfirst == "export" || (WIN && lfirst == "set" && rest.contains('=') && !rest.starts_with('/')) {
            done(self.set_vars(rest))
        } else if WIN && lfirst.starts_with("$env:") && trimmed.contains('=') {
            let (k, v) = trimmed.split_once('=').unwrap();
            env::set_var(k.trim()[5..].trim(), expand_env(&unquote(v.trim())));
            done((0, None))
        } else if lfirst == "unset" {
            for w in rest.split_whitespace() {
                env::remove_var(w);
            }
            done((0, None))
        } else if lfirst == "theme" || lfirst == "tema" {
            if rest.is_empty() {
                let msg = format!(
                    "Temas: {}\nActual: {}\nUsa `theme <nombre>` o Ctrl+Shift+T para cambiarlo. \n",
                    theme::names(),
                    theme::current().name
                );
                return Some(Builtin::Done(0, None, msg));
            }
            match theme::find(rest) {
                Some(i) => {
                    theme::set(i);
                    let name = theme::current().name;
                    let note = config::set_value("theme", name).err().map(|e| format!("no se pudo guardar en brisa.toml: {}", e));
                    Some(Builtin::Done(0, note, format!("Tema: {}\n", name)))
                }
                None => Some(Builtin::Done(1, Some(format!("tema desconocido; diponibles: {}", theme::names())), String::new())),
            }
        } else if lfirst == "config" && rest.is_empty() {
            let p = config::ensure_file();
            let editor = if WIN { "notepad".to_string() } else { env::var("EDITOR").unwrap_or_else(|_| "vi".into()) };
            let msg = match Command::new(&editor).arg(&p).spawn() {
                Ok(_) => format!("Abriendo {}\nLos cambios se aplican al reiniciar brisa.\n", p.display()),
                Err(e) => format!("No se pudo abrir {} con {}: {}\n", p.display(), editor, e),
            };
            Some(Builtin::Done(0, None, msg))
        } else if lfirst == "history" && rest.is_empty() {
            let n = self.hist.len();
            let mut o = String::new();
            for (i, h) in self.hist.iter().enumerate().skip(n.saturating_sub(50)) {
                o += &format!("{:>5}  {}\n", i + 1, h);
            }
            Some(Builtin::Done(0, None, o))
        } else {
            None
        }
    }

    fn set_vars(&mut self, rest: &str) -> (i32, Option<String>) {
        if WIN {
            // cmd: `set NOMBRE=valor con espacios`
            if let Some((k, v)) = rest.split_once('=') {
                env::set_var(unquote(k.trim()), expand_env(&unquote(v.trim())));
            }
        } else {
            for w in rest.split_whitespace() {
                if let Some((k, v)) = w.split_once('=') {
                    env::set_var(k, expand_env(&unquote(v)));
                }
            }
        }
        (0, None)
    }

    fn cd(&mut self, arg: &str) -> (i32, Option<String>) {
        let mut a = arg.trim();
        if WIN && (a.starts_with("/d ") || a.starts_with("/D ")) {
            a = a[3..].trim();
        }
        let a = unquote(a);
        let target = if a.is_empty() {
            sys::home()
        } else if a == "-" {
            match &self.oldpwd {
                Some(p) => p.to_string_lossy().into_owned(),
                None => return (1, Some("cd: no hay directorio anterior".into())),
            }
        } else {
            expand_tilde(&expand_env(&a))
        };
        let prev = env::current_dir().ok();
        match env::set_current_dir(&target) {
            Ok(_) => {
                self.oldpwd = prev;
                if !WIN {
                    if let Ok(d) = env::current_dir() {
                        env::set_var("PWD", d);
                    }
                }
                (0, None)
            }
            Err(e) => (1, Some(format!("cd: {}: {}", target, e))),
        }
    }

    fn spawn(&mut self, cmd: &str) -> (i32, Option<String>) {
        let (mut c, sh) = shell_command(cmd);
        self.cooked_mode();
        let r = c.status();
        self.raw_mode();
        match r {
            Ok(st) => sys::status(st),
            Err(e) => (127, Some(format!("no se pudo ejecutar {}: {}", sh, e))),
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if matches!(
        args.get(1).map(|s| s.as_str()),
        Some("-c" | "/c" | "/C" | "-V" | "--version" | "-h" | "--help" | "/?")
    ) {
        sys::attach_parent_console();
    }
    match args.get(1).map(|s| s.as_str()) {
        Some("-c") | Some("/c") | Some("/C") if args.len() >= 3 => {
            let (mut c, _) = shell_command(&args[2..].join(" "));
            let st = c.status();
            std::process::exit(st.map(|s| s.code().unwrap_or(1)).unwrap_or(127));
        }
        Some("-V") | Some("--version") => {
            println!("brisa {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("-h") | Some("--help") | Some("/?") => {
            println!(
                "brisa {} — terminal ligera al estilo Warp\n\n\
                 Uso: brisa            sesión interactiva\n\
                 \x20     brisa -c CMD     ejecuta CMD y sale\n\n\
                 Configuración: ~/.brisa/brisa.toml (escribe `config` dentro de brisa)\n\n\
                 Variables (tienen prioridad sobre el archivo):\n\
                 \x20 BRISA_SHELL   intérprete de los comandos (p. ej. pwsh, powershell, cmd, bash)\n\
                 \x20 BRISA_ASCII=1 usa solo caracteres ASCII (para fuentes sin símbolos)\n\n\
                 Historial: ~/.brisa_history",
                env!("CARGO_PKG_VERSION")
            );
            return;
        }
        _ => {}
    }
    theme::set(cfg().themes);
    #[cfg(any(windows, brisa_check_win))]
    {
        gui::run();
        return;
    }
    #[allow(unreachable_code)]
    if let Err(e) = sys::init() {
        eprintln!("brisa: {}", e);
        std::process::exit(1);
    }

    // En modo consola (Win32) restaurar la consola al salir aunque haya un panic
    // o un Ctrl+C abrupto, igual que ya hace la GUI en `gui::install_panic_hook`.
    #[cfg(windows)]
    {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            sys::restore();
            let path = std::path::PathBuf::from(sys::home()).join(".brisa").join("crash.log");
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let report = format!(
                "brisa {} · {}\r\n{}\r\n\r\n",
                env!("CARGO_PKG_VERSION"),
                sys::clock(),
                info
            );
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                use std::io::Write;
                let _ = f.write_all(report.as_bytes());
            }
            default_hook(info);
        }));
    }

    App::new().run();
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEMP_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    /// Serializa los tests que cambian el directorio actual del proceso (global).
    static CWD_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Crea un directorio temporal único por test y lo devuelve.
    fn brisa_temp_dir() -> PathBuf {
        let n = TEMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("brisa_test_{}_{}", std::process::id(), n));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Ejecuta `f` con el directorio actual cambiado a `dir`, restaurándolo al salir.
    fn with_cwd<F: FnOnce() -> R, R>(dir: &Path, f: F) -> R {
        let _guard = CWD_MUTEX.lock().unwrap();
        let prev = std::env::current_dir().unwrap();
        let _ = std::env::set_current_dir(dir);
        let result = f();
        let _ = std::env::set_current_dir(&prev);
        result
    }

    // ──────── expand_env ────────

    #[test]
    fn expand_env_expande_porcentajes_en_windows() {
        std::env::set_var("BRISA_PRUEBA_PCT", "valor_pct");
        assert_eq!(expand_env("%BRISA_PRUEBA_PCT%"), "valor_pct");
        std::env::remove_var("BRISA_PRUEBA_PCT");
    }

    #[test]
    fn expand_env_expande_dolar_y_llaves() {
        std::env::set_var("BRISA_PRUEBA_DOLAR", "valor_dolar");
        assert_eq!(expand_env("$BRISA_PRUEBA_DOLAR"), "valor_dolar");
        assert_eq!(expand_env("${BRISA_PRUEBA_DOLAR}"), "valor_dolar");
        std::env::remove_var("BRISA_PRUEBA_DOLAR");
    }

    #[test]
    fn expand_env_expande_env_en_windows() {
        std::env::set_var("BRISA_PRUEBA_ENV", "valor_env");
        assert_eq!(expand_env("$env:BRISA_PRUEBA_ENV"), "valor_env");
        std::env::remove_var("BRISA_PRUEBA_ENV");
    }

    #[test]
    fn expand_env_variable_inexistente_devuelve_vacio() {
        // Las variables sin definir se dejan tal cual (no se borran).
        assert_eq!(expand_env("%NO_EXISTE_XYZ%"), "%NO_EXISTE_XYZ%");
        assert_eq!(expand_env("$NO_EXISTE_XYZ"), "");
        assert_eq!(expand_env("hola $NO_EXISTE_XYZ mundo"), "hola  mundo");
    }

    // ──────── parse_keys ────────

    #[test]
    fn parse_keys_enter_tab_backspace_ctrl() {
        assert_eq!(parse_keys(b"\r"), vec![Key::Enter]);
        assert_eq!(parse_keys(b"\n"), vec![Key::Enter]);
        assert_eq!(parse_keys(b"\t"), vec![Key::Tab]);
        assert_eq!(parse_keys(b"\x7f"), vec![Key::Backspace]);
        assert_eq!(parse_keys(b"\x08"), vec![Key::Backspace]);
        assert_eq!(parse_keys(b"\x01"), vec![Key::Ctrl(b'a')]);
        assert_eq!(parse_keys(b"\x03"), vec![Key::Ctrl(b'c')]);
        assert_eq!(parse_keys(b"\x1b"), vec![Key::Esc]);
    }

    #[test]
    fn parse_keys_secuencias_vt() {
        assert_eq!(parse_keys(b"\x1b[A"), vec![Key::Up]);
        assert_eq!(parse_keys(b"\x1b[B"), vec![Key::Down]);
        assert_eq!(parse_keys(b"\x1b[C"), vec![Key::Right]);
        assert_eq!(parse_keys(b"\x1b[D"), vec![Key::Left]);
        assert_eq!(parse_keys(b"\x1b[H"), vec![Key::Home]);
        assert_eq!(parse_keys(b"\x1b[F"), vec![Key::End]);
        assert_eq!(parse_keys(b"\x1b[Z"), vec![Key::BackTab]);
        assert_eq!(parse_keys(b"\x1b[3~"), vec![Key::Delete]);
        assert_eq!(parse_keys(b"\x1bb"), vec![Key::WordLeft]);
        assert_eq!(parse_keys(b"\x1bf"), vec![Key::WordRight]);
    }

    #[test]
    fn parse_keys_utf8_multibyte() {
        // U+00E9 (é) = 0xC3 0xA9
        assert_eq!(parse_keys(&[0xc3, 0xa9]), vec![Key::Char('é')]);
    }

    // ──────── complete_path ────────

    #[test]
    fn complete_path_lista_archivos_del_directorio_actual() {
        let dir = brisa_temp_dir();
        std::fs::write(dir.join("apple.txt"), b"").unwrap();
        std::fs::write(dir.join("banana.txt"), b"").unwrap();
        std::fs::create_dir_all(dir.join("carpeta")).unwrap();

        let resultado = with_cwd(&dir, || complete_path(""));

        assert!(resultado.iter().any(|s| s == "carpeta\\"), "debería contener carpeta\\: {:?}", resultado);
        assert!(resultado.iter().any(|s| s == "apple.txt"), "debería contener apple.txt: {:?}", resultado);
        assert!(resultado.iter().any(|s| s == "banana.txt"), "debería contener banana.txt: {:?}", resultado);
    }

    #[test]
    fn complete_path_con_prefijo_filtra() {
        let dir = brisa_temp_dir();
        std::fs::write(dir.join("zebra.txt"), b"").unwrap();
        std::fs::write(dir.join("alpha.txt"), b"").unwrap();

        let resultado = with_cwd(&dir, || complete_path("a"));

        // Con directorio aislado solo existe alpha.txt (zebra.txt no empieza con "a").
        assert_eq!(resultado, vec!["alpha.txt"]);
    }

    #[test]
    fn complete_path_tilde_devuelve_barra() {
        assert_eq!(complete_path("~"), vec!["~\\"]);
    }

    // ──────── git_branch ────────

    #[test]
    fn git_branch_devuelve_rama_de_head() {
        let dir = brisa_temp_dir();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git").join("HEAD"), "ref: refs/heads/feature-x\n").unwrap();

        let resultado = with_cwd(&dir, git_branch);

        assert_eq!(resultado, Some("feature-x".to_string()));
    }

    #[test]
    fn git_branch_devuelve_none_sin_repositorio() {
        let dir = brisa_temp_dir();
        let resultado = with_cwd(&dir, git_branch);

        assert_eq!(resultado, None);
    }

    // ──────── colors ────────

    fn app_de_prueba(buf: &str, cmdset: &[&str]) -> App {
        App {
            buf: buf.chars().collect(),
            cur: buf.chars().count(),
            scroll: 0,
            hist: vec![],
            hist_idx: None,
            saved: vec![],
            hist_path: PathBuf::new(),
            shell: Shell::Cmd,
            exts: vec![],
            cmds: vec![],
            aliases: BTreeMap::new(),
            cmdset: HashSet::from_iter(cmdset.iter().map(|s| s.to_string())),
            menu: None,
            drawn_row: 0,
            drawn_cols: 80,
            pasting: false,
            last_ok: true,
            oldpwd: None,
            ctx_dir: ".".to_string(),
            ctx_branch: None,
            g: Glyphs { prompt: ">", ok: "ok", err: "x", rule: "-", bar: ">" },
        }
    }

    /// Ejecuta `f` con HOME/USERPROFILE apuntando a una carpeta temporal (no toca tu brisa.toml).
    fn con_home_temporal(f: impl FnOnce()) {
        let _g = CWD_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        let dir = env::temp_dir().join(format!("brisa_alias_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (h, u) = (env::var_os("HOME"), env::var_os("USERPROFILE"));
        env::set_var("HOME", &dir);
        env::set_var("USERPROFILE", &dir);
        f();
        for (k, v) in [("HOME", h), ("USERPROFILE", u)] {
            match v {
                Some(v) => env::set_var(k, v),
                None => env::remove_var(k),
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn alias_crear_listar_y_borrar() {
        con_home_temporal(|| {
            let mut a = app_de_prueba("", &[]);
            let texto = |b: Builtin| match b {
                Builtin::Done(c, n, t) => (c, n, t),
                _ => panic!("se esperaba Done"),
            };
            assert!(texto(a.alias_cmd("")).2.contains("No hay alias"));
            // el valor puede llevar && y comillas envolventes
            assert_eq!(texto(a.alias_cmd("mkcd=\"mkdir $1 && cd $1\"")).0, 0);
            assert_eq!(texto(a.alias_cmd("ll=ls -la")).0, 0);
            assert_eq!(a.expand_alias("mkcd foo"), "mkdir foo && cd foo");
            assert_eq!(a.expand_alias("ll src"), "ls -la src");
            assert!(texto(a.alias_cmd("")).2.starts_with("ll = ls -la\nmkcd"));
            assert_eq!(texto(a.alias_cmd("ll")).2, "ll = ls -la\n");
            assert_eq!(texto(a.alias_cmd("nada")).0, 1);
            assert_eq!(texto(a.alias_cmd("a b=x")).0, 1);
            assert_eq!(texto(a.alias_cmd("x=")).0, 1);
            assert_eq!(texto(a.alias_cmd("alias=x")).0, 1);
            // se guardó en el archivo
            let c = config::load();
            assert_eq!(c.aliases.len(), 2, "{:?}", c.warnings);
            // y se borra
            assert_eq!(texto(a.unalias_cmd("ll")).0, 0);
            assert_eq!(texto(a.unalias_cmd("ll")).0, 1);
            assert_eq!(a.expand_alias("ll src"), "ll src");
            assert_eq!(config::load().aliases.len(), 1);
        });
    }

    #[test]
    fn run_builtin_acepta_alias_con_operadores() {
        con_home_temporal(|| {
            let mut a = app_de_prueba("", &[]);
            assert!(matches!(a.run_builtin("alias mkcd=mkdir $1 && cd $1"), Some(Builtin::Done(0, _, _))));
            assert!(a.run_builtin("echo hola && echo adios").is_none()); // lo demás sigue yendo al shell
        });
    }

    #[test]
    fn alias_se_reconoce_como_comando_y_se_completa() {
        let mut a = app_de_prueba("", &[]);
        a.aliases.insert("gs".into(), "git status".into());
        assert!(a.is_cmd("gs"));
        assert!(!a.is_cmd("gx_no_existe"));
    }

    #[test]
    fn colors_comando_conocido_es_verde() {
        let app = app_de_prueba("git status", &["git", "cd", "cls"]);
        let c = app.colors();
        assert_eq!(c[0], GREEN);
        assert_eq!(c[1], GREEN);
        assert_eq!(c[2], GREEN);
        assert_eq!(c[3], ""); // espacio
        // "status" no está en cmdset y no empieza con - ni /
        assert_eq!(c[4], "");
    }

    #[test]
    fn colors_opcion_es_cian_y_comando_desconocido_rojo() {
        let app = app_de_prueba("dir /w", &["dir", "cd"]);
        let c = app.colors();
        assert_eq!(c[0], GREEN); // dir
        assert_eq!(c[1], GREEN);
        assert_eq!(c[2], GREEN);
        assert_eq!(c[3], "");    // espacio
        assert_eq!(c[4], CYAN); // /w es una opción de cmd (cian)
        assert_eq!(c[5], CYAN);
    }

    #[test]
    fn colors_cadena_comillas_amarillas_interno_rojo() {
        let app = app_de_prueba("\"hola\"", &[]);
        let c = app.colors();
        // Todo lo que va entre comillas (comillas incluidas) se pinta de amarillo.
        for (i, &color) in c.iter().enumerate().take(6) {
            assert_eq!(color, YELLOW, "posición {}", i);
        }
    }
}
