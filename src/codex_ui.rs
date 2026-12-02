//! Translate the terminal renderer's output into a single Codex footer row.

use crate::{color::Color, style};
use serde_json::{json, Value};

const NODES: usize = 256;
const TEXT: usize = 16 * 1024;
const PAYLOAD: usize = 64 * 1024;
const HREF: usize = 8 * 1024;

#[derive(Default, Clone, Copy, PartialEq)]
struct Paint {
    fg: Option<Color>,
    bg: Option<Color>,
    bold: bool,
    italic: bool,
    underline: bool,
}

impl Paint {
    fn sgr(&mut self, params: &str) {
        let mut fields = params.split(';');
        while let Some(field) = fields.next() {
            let n = if field.is_empty() {
                Some(0)
            } else {
                field.parse::<u8>().ok()
            };
            match n {
                Some(0) => *self = Self::default(),
                Some(1 | 22) => self.bold = n == Some(1),
                Some(3 | 23) => self.italic = n == Some(3),
                Some(4 | 24) => self.underline = n == Some(4),
                Some(39) => self.fg = None,
                Some(49) => self.bg = None,
                Some(n @ 30..=37) => self.fg = Some(Color::Idx(n - 30)),
                Some(n @ 90..=97) => self.fg = Some(Color::Idx(n - 82)),
                Some(n @ 40..=47) => self.bg = Some(Color::Idx(n - 40)),
                Some(n @ 100..=107) => self.bg = Some(Color::Idx(n - 92)),
                Some(n @ (38 | 48 | 58)) => {
                    let mode = fields.next();
                    let mut channel = || fields.next().and_then(|p| p.parse::<u8>().ok());
                    let color = match mode {
                        Some("5") => channel().map(Color::Idx),
                        Some("2") => match (channel(), channel(), channel()) {
                            (Some(r), Some(g), Some(b)) => Some(Color::Rgb([r, g, b])),
                            _ => None,
                        },
                        _ => break,
                    };
                    if let Some(c) = color {
                        match n {
                            38 => self.fg = Some(c),
                            48 => self.bg = Some(c),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn node(self, literal: String, href: Option<&str>) -> (Value, usize) {
        let mut props = serde_json::Map::new();
        if let Some(c) = self.fg {
            props.insert("color".into(), color(c));
        }
        if self.bold {
            props.insert("weight".into(), json!("bold"));
        }
        if self.italic {
            props.insert("italic".into(), json!(true));
        }
        if self.underline {
            props.insert("underline".into(), json!(true));
        }
        let mut node = Value::String(literal);
        let mut count = 1;
        if !props.is_empty() {
            node = json!({"type":"text","props":props,"children":[node]});
            count += 1;
        }
        if let Some(url) = href {
            node = json!({"type":"link","props":{"href":url},"children":[node]});
            count += 1;
        }
        if let Some(c) = self.bg {
            node = json!({"type":"row","props":{"gap":0,"background":color(c)},"children":[node]});
            count += 1;
        }
        (node, count)
    }
}

fn color(c: Color) -> Value {
    const ANSI: [&str; 8] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    if let Color::Idx(i @ 0..=7) = c {
        return json!(ANSI[i as usize]);
    }
    let [r, g, b] = c.rgb();
    json!(format!("#{r:02X}{g:02X}{b:02X}"))
}

// Conservative authority grammar: DNS names, IPv4 and bracketed IPv6, with
// optional port. Unrepresentable targets still display their label.
fn safe_href(url: &str) -> bool {
    if url.len() > HREF
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        || style::sanitize(url) != url
    {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if let Some(v6) = authority.strip_prefix('[') {
        return v6.split_once(']').is_some_and(|(ip, tail)| {
            ip.parse::<std::net::Ipv6Addr>().is_ok()
                && (tail.is_empty() || tail.strip_prefix(':').is_some_and(valid_port))
        });
    }
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    let host = host.strip_suffix('.').unwrap_or(host);
    let last = host.rsplit('.').next().unwrap_or("");
    if last.bytes().all(|b| b.is_ascii_digit()) || last.to_ascii_lowercase().starts_with("0x") {
        return host.parse::<std::net::Ipv4Addr>().is_ok() && port.is_none_or(valid_port);
    }
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && port.is_none_or(valid_port)
}

fn valid_port(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u16>().is_ok()
}

// OSC accepts BEL or ST. DCS, SOS, PM and APC consume through ST only.
fn control_string<'a>(rest: &mut &'a str, osc: bool) -> Option<&'a str> {
    for (i, c) in rest.char_indices() {
        let tail = &rest[i + c.len_utf8()..];
        let next = match c {
            '\x07' if osc => Some(tail),
            '\u{9c}' => Some(tail),
            '\x1b' => tail.strip_prefix('\\'),
            _ => None,
        };
        if let Some(next) = next {
            let body = &rest[..i];
            *rest = next;
            return Some(body);
        }
    }
    *rest = "";
    None
}

fn escape<'a>(mut kind: char, rest: &mut &'a str, paint: &mut Paint, href: &mut Option<&'a str>) {
    if kind == '\x1b' {
        let Some(c) = rest.chars().next() else { return };
        *rest = &rest[c.len_utf8()..];
        kind = match c {
            '[' => '\u{9b}',
            ']' => '\u{9d}',
            'P' | 'X' | '^' | '_' => '\u{90}',
            ' '..='/' => {
                *rest = rest.trim_start_matches(|c| (' '..='/').contains(&c));
                if rest.starts_with(|c| ('0'..='~').contains(&c)) {
                    *rest = &rest[1..];
                }
                return;
            }
            _ => return,
        };
    }
    match kind {
        '\u{9b}' => {
            let Some(i) = rest.find(|c| ('@'..='~').contains(&c)) else {
                *rest = "";
                return;
            };
            if rest.as_bytes()[i] == b'm' {
                paint.sgr(&rest[..i]);
            }
            *rest = &rest[i + 1..];
        }
        '\u{9d}' => {
            if let Some(body) = control_string(rest, true) {
                if let Some(fields) = body.strip_prefix("8;") {
                    *href = fields
                        .split_once(';')
                        .map(|(_, u)| u)
                        .filter(|u| safe_href(u));
                }
            }
        }
        '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => {
            control_string(rest, false);
        }
        _ => {}
    }
}

fn row(children: Vec<Value>) -> Value {
    json!({"type":"row","props":{"gap":0,"wrap":"nowrap"},"children":children})
}

/// Preserve printable content in reading order. Interior line breaks and tabs
/// become spaces. Clip the suffix on protocol limits; Codex clips to viewport.
pub fn from_ansi(input: &str) -> Value {
    let mut rest = input.trim_end_matches(['\r', '\n']);
    let mut paint = Paint::default();
    let mut href = None;
    let mut children = Vec::new();
    let mut nodes = 1;
    let mut bytes = row(vec![]).to_string().len();
    let mut remaining = TEXT;
    while !rest.is_empty() && remaining > 0 {
        // Bound sanitization scratch space even for a very large plugin response.
        let mut window = rest.floor_char_boundary((TEXT + 4).min(rest.len()));
        if rest[..window].ends_with('\r') && rest[window..].starts_with('\n') {
            window += 1;
        }
        let i = rest[..window]
            .find(|c: char| c == '\x1b' || ('\u{80}'..='\u{9f}').contains(&c))
            .unwrap_or(window);
        if i == 0 {
            let c = rest.chars().next().unwrap();
            rest = &rest[c.len_utf8()..];
            escape(c, &mut rest, &mut paint, &mut href);
            continue;
        }
        let literal = style::sanitize(&rest[..i].replace("\r\n", "\n"));
        rest = &rest[i..];
        let end = literal.floor_char_boundary(remaining.min(literal.len()));
        if end == 0 && !literal.is_empty() {
            break;
        }
        if literal.is_empty() {
            continue;
        }
        let (node, count) = paint.node(literal[..end].to_owned(), href);
        let cost = node.to_string().len() + usize::from(!children.is_empty());
        if nodes + count > NODES || bytes + cost > PAYLOAD {
            break;
        }
        nodes += count;
        bytes += cost;
        remaining -= end;
        children.push(node);
        if end < literal.len() {
            break;
        }
    }
    if children.is_empty() {
        Value::Null
    } else {
        row(children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect(tree: &Value) -> (String, usize) {
        fn visit(node: &Value, depth: usize, text: &mut String, nodes: &mut usize) {
            assert!(depth <= 16);
            if node.is_null() {
                return;
            }
            *nodes += 1;
            if let Some(s) = node.as_str() {
                assert_eq!(s, style::sanitize(s));
                text.push_str(s);
            } else {
                assert!(matches!(
                    node["type"].as_str(),
                    Some("row" | "link" | "text")
                ));
                for child in node["children"].as_array().unwrap() {
                    visit(child, depth + 1, text, nodes);
                }
            }
        }
        let mut text = String::new();
        let mut nodes = 0;
        visit(tree, 0, &mut text, &mut nodes);
        assert!(nodes <= NODES && text.len() <= TEXT && tree.to_string().len() <= PAYLOAD);
        (text, nodes)
    }

    #[test]
    fn styles_and_resets() {
        let tree = from_ansi("\x1b[1;3;4;31;48;2;1;2;3mA\x1b[22;23;24;39;49mB\x1b[38;5;196mC");
        let runs = &tree["children"];
        assert_eq!(runs[0]["props"]["background"], "#010203");
        assert_eq!(
            runs[0]["children"][0]["props"],
            json!({"color":"red","weight":"bold","italic":true,"underline":true})
        );
        assert_eq!(runs[1], "B");
        assert_eq!(runs[2]["props"]["color"], "#FF0000");
        assert_eq!(inspect(&tree).0, "ABC");
    }

    #[test]
    fn links_retain_labels() {
        for url in ["https://example.com/a?b=1#z", "HTTP://[::1]:9090/"] {
            let tree = from_ansi(&style::link(url, "label"));
            assert_eq!(tree["children"][0]["props"]["href"], url);
            assert_eq!(inspect(&tree).0, "label");
        }
        for url in [
            "file:///tmp/example",
            "bar://click",
            "//host",
            "http:///nohost",
            "https://bad:port",
            "https://x\\y",
            "https://x/\u{202e}",
            "https://x/\tbad",
            &format!("https://x/{}", "a".repeat(HREF)),
        ] {
            assert_eq!(
                from_ansi(&format!("\x1b]8;;{url}\x07label\x1b]8;;\x07"))["children"],
                json!(["label"])
            );
        }
    }

    #[test]
    fn strips_control_sequences_and_flattens_lines() {
        let input = "a\r\nb\tc\x1b[2K\x1b]0;title\x07\u{90}private\u{9c}\x1b_Gimage\x1b\\\x1b(B\u{202e}\x07\x1b[9md\x1b]unfinished";
        assert_eq!(inspect(&from_ansi(input)).0, "a b cd");
        assert!(from_ansi("\x1b[31m\r\n").is_null());
    }

    #[test]
    fn clips_to_protocol_limits() {
        let input = format!("{}🦀", "x".repeat(TEXT - 1));
        assert_eq!(inspect(&from_ansi(&input)).0.len(), TEXT - 1);
        let input = "\x1b[31mA\x1b[0mB".repeat(300);
        assert_eq!(inspect(&from_ansi(&input)).1, NODES);
        let url = format!("https://host/{}", "a".repeat(HREF - 13));
        let input = style::link(&url, "X").repeat(12);
        let text = inspect(&from_ansi(&input)).0;
        assert_eq!(text, "X".repeat(7));
    }

    #[test]
    fn preset_previews_preserve_visible_fields() {
        for preset in [
            include_str!("../presets/minimal.conf"),
            include_str!("../presets/two-line.conf"),
            include_str!("../presets/powerline.conf"),
        ] {
            let config = crate::conf::parse(preset).unwrap();
            let ansi =
                crate::preview::render_config("burning", &config, Some(100), 1700000000, None);
            let expected =
                style::sanitize(style::strip_codes(&ansi).trim_end_matches(['\r', '\n']));
            assert!(!expected.trim().is_empty());
            assert_eq!(inspect(&from_ansi(&ansi)).0, expected);
        }
    }
}
