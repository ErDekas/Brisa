//! Configuración de brisa: `%USERPROFILE%\.brisa\brisa.toml`.
//! Lee un subconjunto sencillo de TOML (clave = valor, comentarios con #,
//! cadenas, números y booleanos) sin dependencias.

use std::fs;
use std::path::PathBuf;

pub struct Config {
    /// Intérprete de los comandos (cmd, pswh, powershell, ruta a bash.exe...).
    pub shell: Option<String>,
    pub font: String,
    pub font_size: i32,
    pub history_max: usize,
    pub ascii: bool,
    pub suggestions: bool,
    /// Índice en `themes::THEMES`.
    pub themes: usize,
    /// Alias y funciones de la sección `[alias]`: (nombre, plantilla), en orden.
    pub aliases: Vec<(String, String)>,
    /// Problemas encontrados al leer el archivo, para mostrarlos al arrancar.
    pub warnings: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            shell: None,
            font: "Cascadia Mono".into(),
            font_size: 15,
            history_max: 5000,
            ascii: false,
            suggestions: true,
            themes: 0,
            aliases: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

const DEFAULT_FILE: &str = r#"# Configuración de brisa
# Los cambios se aplican al reiniciar brisa. Escribe `config` en brisa para abrir este archivo.

# Intérprete de los comandos: "cmd", "pwsh", "powershell" o una ruta,
# p. ej. 'C:\Program Files\Git\bin\bash.exe' (con comillas simples no hace falta duplicar \).
# shell = "pwsh"

# Tema de la ventana: "oscuro", "claro" o "warp". También se cambia con Ctrl+Shift+T.
# o escribiendo `theme claro` en brisa (se guarda aquí automáticamente).
theme = "oscuro"

# Fuente y tamaño (en puntos) de la ventana de brisa.
font = "Cascadia Mono"
font_size = 15

# Número máximo de comandos que se guardan en memoria del historial.
history_max = 5000

# Sugerencias en gris del historial mientras escribes.
suggestions = true

# Usa solo caracteres ASCII (para fuentes sin símbolos como ❯ ✓ ✗).
ascii = false

# Alias y funciones: se expanden antes de ejecutar cada comando
# (también el que va tras |, ; o &&). Lo que escribas detrás se añade al final
# o va donde pongas $1 ... $9 ($* = todo). Se crean desde brisa con
# `alias ll=dir /w`, se borran con `unalias ll` y `alias` los lista.
[alias]
# ll = "dir /w"
# gs = "git status -sb"
# mkcd = "mkdir $1 && cd $1"
"#;

pub fn path() -> PathBuf {
    PathBuf::from(super::sys::home()).join(".brisa").join("brisa.toml")
}

/// Crea el archivo con valores por defecto si no existe.
pub fn ensure_file()->PathBuf {
    let p = path();
    if !p.exists() {
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&p, DEFAULT_FILE.replace('\n', if super::WIN { "\r\n" } else { "\n" }));
    }
    p
}

pub fn load() -> Config {
    let mut c = Config::default();
    let p = ensure_file();
    let Ok(text) = fs::read_to_string(&p) else { return c };
    parse_into(&mut c, &text);
    c
}

fn parse_into(c: &mut Config, text: &str) {
    // Sección en curso: "" = parte superior del archivo, "alias", o "?" si no la conocemos.
    let mut section = String::new();
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw);
        let line = line.trim();
        if line.is_empty(){
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = name.trim().to_lowercase();
            section = if name == "alias" || name == "aliases" {
                "alias".to_string()
            } else {
                c.warnings.push(format!("brisa.toml, linea {}: sección desconocida `[{}]`", n + 1, name));
                "?".to_string()
            };
            continue;
        }
        let mut warn = |msg: &str| c.warnings.push(format!("brisa.toml, linea {}: {}", n + 1, msg));
        let Some((k, v)) = line.split_once('=') else {
            warn("se esperaba `clave = valor`");
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "shell" => {
                let s = string(v);
                c.shell = if s.is_empty() { None } else { Some(s) };
            }
            "font" => c.font = string(v),
            "font_size" => match v.parse::<i32>() {
                Ok(x) if (6..=72).contains(&x) => c.font_size = x,
                _ => warn("font_size debe ser un número entre 6 y 72"),
            },
            "history_max" => match v.parse::<usize>() {
                Ok(x) if (10..=1_000_000).contains(&x) => c.history_max = x,
                _ => warn("history_max debe ser un número entre 10 y 1000000"),
            },
            "ascii" => match boolean(v) {
                Some(b) => c.ascii = b,
                None => warn("ascii debe ser true o false"),
            },
            "theme" => match super::theme::find(&string(v)) {
                Some(i) => c.themes = i,
                None => warn(&format!("tema desconocido; disponibles: {}", super::theme::names())),
            },
            "suggestions" => match boolean(v) {
                Some(b) => c.suggestions = b,
                None => warn("suggestions debe ser true o false"),
            },
            _ => warn(&format!("Clave desconocida `{}`", k)),
        }
        match section.as_str() {
            "alias" => {
                let name = string(k);
                let value = string(v);
                if !super::alias::valid_name(&name) {
                    warn(&format!("nombre de alias no válido `{}`", name));
                } else if value.trim().is_empty() {
                    warn(&format!("el alias `{}` está vacío", name));
                } else if let Some(old) = c.aliases.iter_mut().find(|(n, _)| *n == name) {
                    old.1 = value; // si se repite, vale el último
                } else {
                    c.aliases.push((name, value));
                }
                continue;
            }
            "?" => continue,
            _ => {}
        }
    }
}

/// Cambia (o añade) `clave = "valor"` en la parte superior del archivo, conservando el resto.
pub fn set_value(key: &str, value: &str) -> std::io::Result<()> {
   edit_file(None, key, Some(value))
}

/// Crea o cambia un alias en la sección `[alias]`.
pub fn set_alias(name: &str, template: &str) -> std::io::Result<()> {
    edit_file(Some("alias"), name, Some(template))
}

/// Borra un alias de la sección `[alias]`.
pub fn remove_alias(name: &str) -> std::io::Result<()> {
    edit_file(Some("alias"), name, None)
}

fn edit_file(section: Option<&str>, key: &str, value: Option<&str>) -> std::io::Result<()> {
    let p = ensure_file();
    let text = fs::read_to_string(&p).unwrap_or_default();
    fs::write(&p, edit_key(&text, section, key, value))
}

/// Nombre de sección si la línea es una cabecera `[nombre]`.
fn header(line: &str) -> Option<String> {
    let l = strip_comment(line);
    l.trim().strip_prefix('[')?.strip_suffix(']').map(|n| n.trim().to_lowercase())
}

/// Clave de una línea `clave = valor` (sin comillas).
fn line_key(line: &str) -> Option<String> {
    let (k, _) = strip_comment(line).split_once('=')?;
    Some(string(k.trim()))
}

/// Cadena TOML entre comillas dobles, con los escapes necesarios.
fn quote(v: &str) -> String {
    let mut o = String::from("\"");
    for c in v.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
} 

/// Clave tal cal si es simple (`ll`, `git-st`); entre comillas si no (`".."`)`.
fn fmt_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        k.to_string()
    } else {
        quote(k)
    }
}

/// Devuelve el texto con `key` cambiada, añadida (`Some`)`o borrada (`None`) dentro de
/// `section` (`None` = parte superior, antes de la primera `[sección]`).
/// Conserva el resto del archivo y su tipo de salto de línea.
fn edit_key(text: &str, section: Option<&str>, key: &str, value: Option<&str>) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let new_line = value.map(|v| format!("{} = {}", fmt_key(key), quote(v)));

    // Rango de líneas de la sección: start..end
    let (start, end) = match section {
        None => (0, lines.iter().position(|l| header(l).is_some()).unwrap_or(lines.len())),
        Some(name) => {
            let is_it = |l: &String| header(l).is_some_and(|h| h == name || (name == "alias" && h == "aliases"));
            match lines.iter().position(is_it) {
                Some(i) => {
                    let end = lines[i + 1..].iter().position(|l| header(l).is_some()).map_or(lines.len(), |p| i + 1 + p);
                    (i + 1, end)
                }
                None => {
                    if let Some(nl_) = new_line {
                        while lines.last().is_some_and(|l| l.trim().is_empty()) {
                            lines.pop();
                        }
                        if !lines.is_empty() {
                            lines.push(String::new());
                        }
                        lines.push(format!("[{}]", name));
                        lines.push(nl_);
                    }
                    return lines.join(nl) + nl;
                }
            }
        }
    };

    let found = (start..end).find(|&i| line_key(&lines[i]).as_deref() == Some(key));
    match (found, new_line) {
        (Some(i), Some(l)) => lines[i] = l,
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(l)) => {
            // Justo después de la última línea con contenido (los comentarios sueltos no cuentan).
            let at = (start..end)
                .rev()
                .find(|&i| {
                    let t = lines[i].trim();
                    !t.is_empty() && !t.starts_with('#')
                })
                .map_or(start, |i| i + 1);
            lines.insert(at, l);
        }
        (None, None) => {}
    }
    lines.join(nl) + nl
}

/// Quita un comentario `#` que no esté dentro de comillas.
fn strip_comment(s: &str) -> &str {
    let mut q: Option<char> = None;
    let mut esc = false;
    for (i, ch) in s.char_indices() {
        match q {
            Some('"') if esc => esc = false,
            Some('"') if ch == '\\' => esc = true,
            Some(qc) if ch == qc => q = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => q = Some(ch),
            None if ch == '#' => return &s[..i],
            None => {}
        }
    }
    s
}

/// "text" (con escapes \\ y \") o 'texto' literal. Sin comillas, se toma tal cual.
fn string(v: &str) -> String {
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        return v[1..v.len() - 1].to_string();
    }
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let mut o = String::new();
        let mut it = v[1..v.len() - 1].chars();
        while let Some(ch) = it.next() {
            if ch == '\\' {
                match it.next() {
                    Some('n') => o.push('\n'),
                    Some('t') => o.push('\t'),
                    Some(x) => o.push(x),
                    None => o.push('\\'),
                }
            } else {
                o.push(ch);
            }
        }
        return o;
    }
    v.to_string()
}

fn boolean(v: &str) -> Option<bool> {
    match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None, 
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(t: &str) -> Config {
        let mut c = Config::default();
        parse_into(&mut c, t);
        c
    }

    #[test]
    fn lee_valores() {
        let c = parse("shell = \"pwsh\"\nfont_size = 18 # grande\nsuggestions = false\n");
        assert_eq!(c.shell.as_deref(), Some("pwsh"));
        assert_eq!(c.font_size, 18);
        assert!(!c.suggestions);
        assert!(c.warnings.is_empty());
    }

    #[test]
    fn rutas_de_windows() {
        let c = parse("shell = 'C:\\Program Files\\Git\\bin\\bash.exe'");
        assert_eq!(c.shell.as_deref(), Some("C:\\Program Files\\Git\\bin\\bash.exe"));
        let c = parse("shell = \"C:\\\\Git\\\\bash.exe\"");
        assert_eq!(c.shell.as_deref(), Some("C:\\Git\\bash.exe"));
    }

    #[test]
    fn avisa_de_errores_sin_romper() {
        let c = parse("font_size = enorme\ncolor = 3\nbasura\n");
        assert_eq!(c.font_size, 15);
        assert_eq!(c.warnings.len(), 3);
    }

    #[test]
    fn lee_el_tema() {
        assert_eq!(parse("theme = \"warp\"").themes, 2);
        let c = parse("theme = \"rosa\"");
        assert_eq!(c.themes, 0);
        assert_eq!(c.warnings.len(), 1);
    }
    #[test]
    fn archivo_por_defecto_es_valido() {
        let c = parse(DEFAULT_FILE);
        assert!(c.warnings.is_empty());
        assert!(c.aliases.is_empty()); // los ejemplos van comentados
    }
}