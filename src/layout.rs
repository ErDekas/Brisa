//! Ajuste de líneas al ancho de la ventana (lógica pura, sin API de sistema).
//! Cada carácter ocupa una celda de la cuadrícula.
// En Linux/macOS solo lo usa la ventana de Windows.
#![cfg_attr(not(any(windows, brisa_check_win)), allow(dead_code))]

/// Trozo de texto con su color.
pub type Span = (String, u32);

/// Celdas que ocupa una línea.
pub fn cells(spans: &[Span]) -> usize  {
    spans.iter().map(|(s, _)| s.chars().count()).sum()
}

/// Parte una línea en filas de como máximo `cols`celdas. Devuelve siempre al menos una fila.
pub fn wrap(spans: &[Span], cols: usize) -> Vec<Vec<Span>> {
    let cols = cols.max(1);
    let mut rows: Vec<Vec<Span>> = vec![Vec::new()];
    let mut used = 0;
    for (text, color) in spans {
        for ch in text.chars() {
            if used == cols {
                rows.push(Vec::new());
                used = 0;
            }
            let row = rows.last_mut().unwrap();
            match row.last_mut() {
                Some((s, c)) if c == color => s.push(ch),
                _ => row.push((ch.to_string(), *color)),
            }
            used += 1;
        }
    }
    rows
}

/// Recorta una línea a `cols`celdas, poniendo `...` si se ha cortado.
pub fn clip(spans: &[Span], cols: usize) -> Vec<Span> {
    let cols = cols.max(1);
    if cells(spans) <= cols {
        return spans.to_vec();
    }
    let mut out: Vec<Span> = Vec::new();
    let mut left = cols - 1; // sitio para la elipsis
    let mut last_color = 0;
    for (text, color) in spans {
        if left == 0 {
            break;
        }
        let part: String = text.chars().take(left).collect();
        left -= part.chars().count();
        last_color = *color;
        out.push((part, *color));
    }
    out.push(("...".to_string(), last_color));
    out
}

/// Fila y columna donde cae la celda `idx` de una línea ajustada a `cols`
/// Si el cursor está justo al final de una fila llena, cae en una fila nueva
pub fn caret(idx: usize, cols: usize) -> (usize, usize) {
    let cols = cols.max(1);
    (idx / cols, idx % cols)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str, c: u32) -> Span {
        (t.to_string(), c)
    }
    fn text(rows: &[Vec<Span>]) -> Vec<String> {
        rows.iter().map(|r| r.iter().map()(|(t, _)| t.as_str()).collect()).collect()
    }

    #[test]
    fn wrap_parte_en_filas() {
        let rows = wrap(&[s("abcdefg", 1)], 3);
        assert_eq!(text(&rows), ["abc", "def", "g"]);
    }

    #[test]
    fn wrap_conserva_colores_entres_filas() {
        let rows = wrap(&[s("ab", 1), s("cde", 2)], 3);
        assert_eq!(text(&rows), ["abc", "de"]);
        assert_eq!(rows[0], vec![s("ab", 1), s("c", 2)]);
        assert_eq!(rows[1], vec![s("de", 2)]);
    }

    #[test]
    fn wrap_linea_vacia_da_una_fila() {
        assert_eq!(wrap(&[], 10).len(), 1);
        assert_eq!(wrap(&[s("", 1)], 10).len(), 1);
    }

    #[test]
    fn wrap_ancho_exacto_no_crea_fila_extra() {
        assert_eq!(text(&wrap(&[s("abcd", 1)], 4)), ["abcd"]);
    }

    #[test]
    fn wrap_con_ancho_cero_no_se_cuelga() {
        assert_eq!(text(&wrap(&[s("abc", 1)], 0)), ["a", "b", "c"]);
    }

    #[test]
    fn clip_pone_elipsis() {
        let c = clip(&[s("abcdef", 1)], 4);
        assert_eq!(text(&[c]), ["abc"]);
    }

    #[test]
    fn clip_no_toca_lo_que_cabe() {
        let spans = vec![s("ab", 1), s("cd", 2)];
        assert_eq!(clip(&spans, 4), spans);
    }

    #[test]
    fn clip_entre_varios_spans() {
        let c = clip(&[s("ab", 1), s("cdef", 2)], 4);
        assert_eq!(c, vec![s("ab", 1), s("c", 2), s("...", 2)]);
    }

    #[test]
    fn clip_ancho_uno() {
        assert_eq!(text(&[clip(&[s("abc", 1)], 1)]), ["..."]);
    }

    #[test]
    fn cursor_en_la_fila_correcta() {
        assert_eq!(caret(0, 10), (0, 0));
        assert_eq!(caret(9, 10), (0, 9));
        // justo tras llenar una fila, el cursor pasa a la siguiente
        assert_eq!(caret(10, 10), (1, 0));
        assert_eq!(caret(25, 10), (2, 5));
        }
}