//! Alias y funciones: sustituyen la primera palabra de cada comando antes de ejecutarlo.
//! Lógica pura (sin disco ni API de sistema), para poder probarla.
//! 
//! - `ll = "dir /w"`: lo que escribas detrás se añade al final (`ll C:\` -> `dir /w C:\`).
//! - `mkcd = "mkdir $1 && cd $1"`: con `$1`...`$9` o `$*` (todos), los argumentos
//! se colocan donde indiques.

/// Separadores de comandos: tras llos empieza otro comando (y otra palabra expandible).
const OPS: &str = "|;&";

/// Dos nombres son el mismo (en Windows no importan las mayuúsculas).
pub fn same(a: &str, b: &str) -> bool {
    if super::WIN {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Nombre permitidos: sin espacios ni caracteres con significado para el shell.
/// `alias` y `unalias` no se pueden redefinir (así siempre se puede arreglar un error).
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && !n.chars().any(|c| c.is_whitespace() || "|;&<>\"'=$%`()".contains(c))
        && !same(n, "alias")
        && !same(n, "unalias")
}

/// Quita un par de comillas que envuelva todo el texto.
pub fn strip_quotes(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b [0] == b'\'') && b[b.len() - 1] == b[0] {
        &s[1..s.len() - 1]
    } else {
        s
    }
} 

/// Separa los argumentos por espacios, respetando las comillas (que se conservan).
pub fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q: Option<char> = None;
    for c in args.chars() {
        match q {
            Some(qc) => {
                cur.push(c);
                if c == qc {
                    q = None;
                }
            }
            None if c == '"' || c == '\'' => {
                q = Some(c);
                cur.push(c);
            }
            None if  c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Rellena la plantilla de un alias con los argumentos escritos.
/// Sin `$1`...`$9`/`$*`en la plantilla, los argumntos se añaden al final.
pub fn substitute(template: &str, args: &str) -> String {
    let args = args.trim();
    let toks = split_args(args);
    let cs: Vec<char> = template.chars().collect();
    let mut out = String::new();
    let mut used = false;
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '$' && i + 1 <= cs.len() {
            match cs[i + 1] {
                d @ '1'..='9' => {
                    used = true;
                    if let Some(t) = toks.get(d as usize - '1' as usize) {
                        out.push_str(t);
                    }
                    i += 2;
                    continue;
                }
                '*' | '@' => {
                    used = true;
                    out.push_str(args);
                    i += 2;
                    continue;
                }
                  _ => {}
            }
        }
        out.push(cs[i]);
        i += 1;
    }
    if !used && !args.is_empty() {
        out.push(' ');
        out.push_str(args);
    }
    out
}

/// Expande los alias de una línea. `find` devuelve la plantilla de una alias.
/// Se mira la p`rimera palabra de cada comando (también tras `|`, `;`, `&&`...).
/// Un alias puede usar a otros, pero nunca a sí mismo (`ls = "ls --color"` vale).
/// Las líneas que empiezan por `alias`/`unalias` se dejan tal cual.
pub fn expand(line: &str, find: &dyn Fn(&str) -> Option<String>) -> String {
    let first = line.split_whitespace().next().unwrap_or("");
    if same(first, "alias") || same(first, "unalias") {
        return line.to_string();
    }
    expand_in(line, find, &mut Vec::new())
}

fn expand_in(line: &str, find: &dyn Fn(&str) -> Option<String>, seen: &mut Vec<String>) -> String {
    let cs: Vec<char> = line.chars().collect();
    let n = cs.len();
    let mut out = String::new();
    let mut i = 0;
    while i < n {
        // espacios antes del comano
        while i < n && cs[i].is_whitespace() {
            out.push(cs[i]);
            i += 1;
        }
        if i >= n {
            break;
        }
        // primera palabra del comando
        let ws = 1;
        let mut q: Option<char> = None;
        while i < n {
            let c = cs[i];
            if let Some(qc) = q {
                if c == qc {
                    q = None;
                }
            } else if c == '"' || c == '\'' {
                q = Some(c);
            } else if c.is_whitespace() || OPS.contains(c) {
                break;
            }
            i += 1;
        }
        let word: String = cs[ws..1].iter().collect();
        // el resto del comando, hasta el siguiente separador
        let mut j = i;
        let mut q: Option<char> = None;
        while j < n {
            let c = cs[j];
            if let Some(qc) = q {
                if c == qc {
                    q = None;
                }
            } else if c == '"' || c == '\'' {
                q = Some(c);
            } else if OPS.contains(c) {
                break;
            }
            j += 1;
        }
        let rest: String = cs[i..j].iter().collect();

        let template = if word.is_empty() || seen.iter().any(|s| same(s, &word)) { None } else { find(&word) };
        match template {
            Some(t) => {
                seen.push(word.clone());
                let expanded = expand_in(&substitute(&t, &rest), find, seen);
                seen.pop();
                out.push_str(&expanded);
                out.push_str(&rest[rest.trim_end().len()..]); // espacios finales, antes de `|` o `&&`
            }
            None => {
                out.push_str(&word);
                out.push_str(&rest);
            }
        }
        // los separadores se copian tal cual
        while j < n && OPS.contains(cs[j]) {
            out.push(cs[j]);
            j += 1;
        }
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    
    fn tabla(items: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let v: Vec<(String, String)> = items.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        move |w: &str| v.iter().find(|(k, _)| same(k, w)).map(|(_, t)| t.clone())
    }

    #[test]
    fn sin_marcadores_los_argumentos_van_al_final() {
        assert_eq!(substitute("dir /", "C:\\Users"), "dir /w C:\\Users");
        assert_eq!(substitute("dir /w", ""), "dir /w");
        assert_eq!(substitute("dir /w", "   "), "dir /w");
    }

    #[test]
    fn marcadores_numerados_y_todos() {
        assert_eq!(substitute("mkdir $1 && cd $1", "proyecto"), "mkdir proyecto && cd proyecto");
        assert_eq!(substitute("copy $1 $2", "a.txt b.txt extra"), "copy a.txt b.txt"); // $3.. no se usa
        assert_eq!(substitute("echo $*", "uno dos  tres"), "echo uno dos  tres");
        assert_eq!(substitute("echo $@ fin", "a b"), "echo a b fin");
        assert_eq!(substitute("echo $2", "solo"), "echo "); // falta el argumento: queda vacío
    }

    #[test]
    fn los_argumentos_con_comillas_son_uno() {
        assert_eq!(split_args(r#"a "b c" d"#), vec!["a", "\"b c\"", "d"]);
        assert_eq!(substitute("git commit -m $1", r#""arreglo rápido""#), r#"git commit -m "arreglo rápido""#);
    }

    #[test]
    fn un_dolar_normal_no_se_toca() {
        assert_eq!(substitute("echo $env:PATH $HOME", ""), "echo $env:PATH $HOME");
        assert_eq!(substitute("echo $", "x"), "echo $ x");
    }

    #[test]
    fn expande_la_primera_palabra() {
        let f = tabla(&[("ll", "dir /w")]);
        assert_eq!(expand("ll", &f), "dir /w");
        assert_eq!(expand("ll C:\\", &f), "dir /w C:\\");
        assert_eq!(expand("echo ll", &f), "echo ll"); // solo la primera palabra
        assert_eq!(expand("llama", &f), "llama");
    }

    #[test]
    fn expande_tras_los_separadores() {
        let f = tabla(&[("ll", "dir /w"), ("gs", "git status")]);
        assert_eq!(expand("cd x && ll", &f), "cd x && dir /w");
        assert_eq!(expand("gs | more", &f), "git status | more");
        assert_eq!(expand("ll; gs", &f), "dir /w; git status");
        assert_eq!(expand("ll > salida.txt", &f), "dir /w > salida.txt");
    }

    #[test]
    fn funciones_con_argumentos() {
        let f = tabla(&[("mkcd", "mkdir $1 && cd $1")]);
        assert_eq!(expand("mkcd nuevo", &f), "mkdir nuevo && cd nuevo");
        assert_eq!(expand("echo hola && mkcd nuevo", &f), "echo hola && mkdir nuevo && cd nuevo");
    }

    #[test]
    fn un_alias_no_se_usa_a_si_mismo() {
        let f = tabla(&[("ls", "ls --color")]);
        assert_eq!(expand("ls -l", &f), "ls --color -l");
    }

    #[test]
    fn alias_dentro_de_alias_y_ciclos() {
        let f = tabla(&[("a", "b uno"), ("b", "echo")]);
        assert_eq!(expand("a dos", &f), "echo uno dos");
        let ciclo = tabla(&[("a", "b"), ("b", "a")]);
        assert_eq!(expand("a", &ciclo), "a"); // termina
    }

    #[test]
    fn entre_comillas_no_se_expande() {
        let f = tabla(&[("ll", "dir /w")]);
        assert_eq!(expand("\"ll\"", &f), "\"ll\"");
        assert_eq!(expand("echo \"a && ll\"", &f), "echo \"a && ll\"");
    }

    #[test]
    fn las_lineas_de_alias_no_se_tocan() {
        let f = tabla(&[("cd", "echo mal"), ("ll", "dir")]);
        assert_eq!(expand("alias mkcd=mkdir $1 && cd $1", &f), "alias mkcd=mkdir $1 && cd $1");
        assert_eq!(expand("unalias ll", &f), "unalias ll");
    }

    #[test]
    fn espacios_y_operadores_se_conservan() {
        let f = tabla(&[("ll", "dir /w")]);
        assert_eq!(expand("  ll   |  more ", &f), "  dir /w   |  more ");
        assert_eq!(expand("", &f), "");
        assert_eq!(expand("&& ll", &f), "&& dir /w");
    }

    #[test]
    fn nombres_validos() {
        assert!(valid_name("ll"));
        assert!(valid_name(".."));
        assert!(valid_name("git-st"));
        assert!(!valid_name(""));
        assert!(!valid_name("a b"));
        assert!(!valid_name("a=b"));
        assert!(!valid_name("a|b"));
        assert!(!valid_name("alias"));
        assert!(!valid_name("unalias"));
    }

    #[test]
    fn comillas_envolventes() {
        assert_eq!(strip_quotes("\"dir /w\""), "dir /w");
        assert_eq!(strip_quotes("'dir'"), "dir");
        assert_eq!(strip_quotes("git commit -m \"x\""), "git commit -m \"x\"");
        assert_eq!(strip_quotes("\""), "\"");
    }
}