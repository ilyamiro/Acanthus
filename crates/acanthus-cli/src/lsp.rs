use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::rc::Rc;

use acanthus_markup::{Diagnostic, Functions, Span, TokenKind, Value as AcnValue, build, lex, parse_all};
use acanthus_runtime::Theme;
use acanthus_scene::{Fonts, Scene};
use acanthus_widgets::standard_registry;
use serde_json::{Value, json};

use crate::{Declared, complete};

pub(crate) fn run(args: &[String]) -> Result<i32, String> {
    let mut globals = vec!["log".to_owned()];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--global" => globals.push(it.next().ok_or("--global needs a name")?.clone()),
            _ => return Err(format!("lsp does not take `{a}`")),
        }
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    serve(&mut reader, &mut writer, globals).map_err(|e| e.to_string())
}

pub(crate) fn serve(reader: &mut dyn BufRead, writer: &mut dyn Write, globals: Vec<String>) -> io::Result<i32> {
    let mut server = Server { docs: HashMap::new(), globals, shutdown: false };
    while let Some(msg) = read_message(reader)? {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => {
                let result = json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "completionProvider": { "triggerCharacters": [".", ":"] },
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "referencesProvider": true,
                        "renameProvider": true
                    },
                    "serverInfo": { "name": "acanthus-lsp", "version": env!("CARGO_PKG_VERSION") }
                });
                reply(writer, id, result)?;
            }
            "initialized" => {}
            "shutdown" => {
                server.shutdown = true;
                reply(writer, id, Value::Null)?;
            }
            "exit" => return Ok(i32::from(!server.shutdown)),
            "textDocument/didOpen" => {
                if let (Some(uri), Some(text)) = (
                    params.pointer("/textDocument/uri").and_then(Value::as_str),
                    params.pointer("/textDocument/text").and_then(Value::as_str),
                ) {
                    server.docs.insert(uri.to_owned(), text.to_owned());
                    let diags = server.diagnostics(text);
                    publish_diagnostics(writer, uri, diags)?;
                }
            }
            "textDocument/didChange" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str)
                    && let Some(text) = params
                        .pointer("/contentChanges")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.last())
                        .and_then(|c| c.get("text"))
                        .and_then(Value::as_str)
                {
                    server.docs.insert(uri.to_owned(), text.to_owned());
                    let diags = server.diagnostics(text);
                    publish_diagnostics(writer, uri, diags)?;
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) {
                    server.docs.remove(uri);
                    publish_diagnostics(writer, uri, Vec::new())?;
                }
            }
            "textDocument/completion" => {
                let items = server.completion(&params);
                reply(writer, id, json!(items))?;
            }
            "textDocument/hover" => {
                let hover = server.hover(&params).unwrap_or(Value::Null);
                reply(writer, id, hover)?;
            }
            "textDocument/definition" => {
                let loc = server.definition(&params).unwrap_or(Value::Null);
                reply(writer, id, loc)?;
            }
            "textDocument/references" => {
                let locs = server.references(&params);
                reply(writer, id, json!(locs))?;
            }
            "textDocument/rename" => {
                let edit = server.rename(&params).unwrap_or(Value::Null);
                reply(writer, id, edit)?;
            }
            _ => {
                if let Some(id) = id {
                    write_message(
                        writer,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32601, "message": format!("method not found: {method}") }
                        }),
                    )?;
                }
            }
        }
    }
    Ok(0)
}

struct Server {
    docs: HashMap<String, String>,
    globals: Vec<String>,
    shutdown: bool,
}

impl Server {
    fn diagnostics(&self, src: &str) -> Vec<Value> {
        let theme = Theme::new();
        let tokens = theme.tokens;
        let registry =
            standard_registry().with_colors(move |role| theme.role(role)).with_scales(move |scale| tokens.scale(scale));
        let mut functions = Functions::standard();
        functions.register("log", 1..=1, |_| Ok(AcnValue::Null));
        functions.register("t", 1..=1, |a| Ok(a.first().cloned().unwrap_or(AcnValue::Text(String::new()))));
        functions.register("action", 1..=3, |_| Ok(AcnValue::Null));
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        let errors: Vec<Diagnostic> = match parse_all(src) {
            Ok(doc) => {
                build(&doc, &registry, Rc::new(functions), Rc::new(Declared(self.globals.clone())), &mut scene, root)
                    .err()
                    .unwrap_or_default()
            }
            Err(errors) => errors,
        };
        errors
            .into_iter()
            .map(|d| {
                let message = match d.hint {
                    Some(hint) => format!("{}; {hint}", d.message),
                    None => d.message,
                };
                json!({
                    "range": span_to_range(src, d.span),
                    "severity": 1,
                    "source": "acanthus",
                    "message": message
                })
            })
            .collect()
    }

    fn doc_and_pos<'a>(&'a self, params: &'a Value) -> Option<(&'a str, &'a str, usize, usize)> {
        let uri = params.pointer("/textDocument/uri").and_then(Value::as_str)?;
        let line = params.pointer("/position/line").and_then(Value::as_u64)? as usize;
        let ch = params.pointer("/position/character").and_then(Value::as_u64)? as usize;
        let src = self.docs.get(uri)?.as_str();
        Some((uri, src, line, ch))
    }

    fn completion(&self, params: &Value) -> Vec<Value> {
        let Some((_, src, line, ch)) = self.doc_and_pos(params) else { return Vec::new() };
        complete::items(src, line + 1, ch + 1)
            .into_iter()
            .map(|(kind, label, detail)| {
                let lsp_kind = match kind {
                    "component" => 7,
                    "prop" => 10,
                    _ => 3,
                };
                json!({ "label": label, "kind": lsp_kind, "detail": detail })
            })
            .collect()
    }

    fn hover(&self, params: &Value) -> Option<Value> {
        let (_, src, line, ch) = self.doc_and_pos(params)?;
        let offset = position_to_offset(src, line, ch);
        let (word, span) = word_at(src, offset)?;
        let registry = standard_registry();
        let text = if let Some(component) = registry.get(&word) {
            let props: Vec<String> =
                component.props().iter().map(|p| format!("`{}: {}`", p.name, p.kind.word())).collect();
            format!("**{}**\n\nProps: {}", component.name(), props.join(", "))
        } else if let Some(parent) = complete::enclosing(&src[..span.start])
            && let Some(component) = registry.get(&parent)
            && let Some(prop) = component.props().iter().find(|p| p.name == word)
        {
            let extra = prop
                .role
                .map(|r| format!(" (theme role `{r}`)"))
                .or_else(|| prop.scale.map(|s| format!(" (token `{s}`)")))
                .unwrap_or_default();
            format!("`{}.{}`: `{}`{extra}", component.name(), prop.name, prop.kind.word())
        } else if let Some(doc) = function_doc(&word) {
            doc.to_owned()
        } else if let Some((kind, _)) = find_declarations(src).into_iter().find(|(_, (name, _))| *name == word) {
            format!("`{kind} {word}`")
        } else {
            return None;
        };
        Some(json!({
            "contents": { "kind": "markdown", "value": text },
            "range": span_to_range(src, span)
        }))
    }

    fn definition(&self, params: &Value) -> Option<Value> {
        let (uri, src, line, ch) = self.doc_and_pos(params)?;
        let offset = position_to_offset(src, line, ch);
        let (word, _) = word_at(src, offset)?;
        let (_, (_, span)) = find_declarations(src).into_iter().find(|(_, (name, _))| *name == word)?;
        Some(json!({ "uri": uri, "range": span_to_range(src, span) }))
    }

    fn references(&self, params: &Value) -> Vec<Value> {
        let Some((uri, src, line, ch)) = self.doc_and_pos(params) else { return Vec::new() };
        let offset = position_to_offset(src, line, ch);
        let Some((word, _)) = word_at(src, offset) else { return Vec::new() };
        symbol_spans(src, &word)
            .into_iter()
            .map(|span| json!({ "uri": uri, "range": span_to_range(src, span) }))
            .collect()
    }

    fn rename(&self, params: &Value) -> Option<Value> {
        let (uri, src, line, ch) = self.doc_and_pos(params)?;
        let new_name = params.get("newName").and_then(Value::as_str)?;
        let offset = position_to_offset(src, line, ch);
        let (word, _) = word_at(src, offset)?;
        let spans = symbol_spans(src, &word);
        if spans.is_empty() {
            return None;
        }
        let edits: Vec<Value> =
            spans.into_iter().map(|span| json!({ "range": span_to_range(src, span), "newText": new_name })).collect();
        let mut changes = serde_json::Map::new();
        changes.insert(uri.to_owned(), Value::Array(edits));
        Some(json!({ "changes": changes }))
    }
}

fn function_doc(name: &str) -> Option<&'static str> {
    Some(match name {
        "min" => "`min(a, ...)` — smallest of one or more numbers.",
        "max" => "`max(a, ...)` — largest of one or more numbers.",
        "clamp" => "`clamp(v, lo, hi)` — clamps `v` to `[lo, hi]`.",
        "abs" => "`abs(x)` — absolute value of `x`.",
        "round" => "`round(x)` — rounds `x` to the nearest whole number.",
        "floor" => "`floor(x)` — largest whole number not above `x`.",
        "ceil" => "`ceil(x)` — smallest whole number not below `x`.",
        "mix" => "`mix(a, b, t)` — blends two colours or numbers by `t`.",
        "len" => "`len(x)` — length of a list or character count of text.",
        "fmt_time" => "`fmt_time(seconds)` — formats seconds as `M:SS` or `H:MM:SS`.",
        "t" => "`t(key)` — translates a dotted i18n key.",
        "action" => "`action(command, target?, extra?)` — dispatches a registered host action.",
        _ => return None,
    })
}

fn find_declarations(src: &str) -> Vec<(&'static str, (String, Span))> {
    let Ok(tokens) = lex(src) else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        match &tokens[i].kind {
            TokenKind::Ident(w) if w == "id" => {
                if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokenKind::Punct(":")))
                    && let Some(t) = tokens.get(i + 2)
                    && let TokenKind::Ident(name) = &t.kind
                {
                    out.push(("id", (name.clone(), t.span)));
                }
            }
            TokenKind::Ident(w) if w == "property" => {
                if let Some(t) = tokens.get(i + 1)
                    && let TokenKind::Ident(name) = &t.kind
                    && matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokenKind::Punct(":")))
                {
                    out.push(("property", (name.clone(), t.span)));
                }
            }
            _ => {}
        }
    }
    out
}

fn symbol_spans(src: &str, name: &str) -> Vec<Span> {
    let decls = find_declarations(src);
    if !decls.iter().any(|(_, (n, _))| n == name) {
        return Vec::new();
    }
    let Ok(tokens) = lex(src) else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        let TokenKind::Ident(ident) = &tokens[i].kind else { continue };
        if ident != name {
            continue;
        }
        let prev = i.checked_sub(1).and_then(|j| tokens.get(j)).map(|t| &t.kind);
        let next = tokens.get(i + 1).map(|t| &t.kind);
        let is_prop_decl = matches!(prev, Some(TokenKind::Ident(w)) if w == "property");
        let is_member_after_dot = matches!(prev, Some(TokenKind::Punct(".")));
        let is_prop_assign_key = matches!(next, Some(TokenKind::Punct(":"))) && !is_prop_decl;
        if !is_member_after_dot && !is_prop_assign_key {
            out.push(tokens[i].span);
        }
    }
    out
}

fn position_to_offset(src: &str, line: usize, character: usize) -> usize {
    let mut offset = 0;
    for (idx, text) in src.split_inclusive('\n').enumerate() {
        if idx == line {
            let extra: usize = text.chars().take(character).map(char::len_utf8).sum();
            return (offset + extra).min(src.len());
        }
        offset += text.len();
    }
    src.len()
}

fn offset_to_position(src: &str, offset: usize) -> Value {
    let upto = &src[..offset.min(src.len())];
    let line = upto.matches('\n').count();
    let ch = upto.rsplit('\n').next().map_or(0, |l| l.chars().count());
    json!({ "line": line, "character": ch })
}

fn span_to_range(src: &str, span: Span) -> Value {
    json!({
        "start": offset_to_position(src, span.start),
        "end": offset_to_position(src, span.end.max(span.start))
    })
}

fn word_at(src: &str, offset: usize) -> Option<(String, Span)> {
    let bytes = src.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut pos = offset.min(bytes.len());
    if pos == bytes.len() || !is_word(bytes[pos]) {
        if pos > 0 && is_word(bytes[pos - 1]) {
            pos -= 1;
        } else {
            return None;
        }
    }
    let mut start = pos;
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    Some((src[start..end].to_owned(), Span { start, end }))
}

fn reply(writer: &mut dyn Write, id: Option<Value>, result: Value) -> io::Result<()> {
    let Some(id) = id else { return Ok(()) };
    write_message(writer, &json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn publish_diagnostics(writer: &mut dyn Write, uri: &str, diagnostics: Vec<Value>) -> io::Result<()> {
    write_message(
        writer,
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": { "uri": uri, "diagnostics": diagnostics }
        }),
    )
}

fn read_message(reader: &mut dyn BufRead) -> io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            content_length = val.trim().parse().ok();
        }
    }
    let len = content_length.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length"))?;
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let value: Value = serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(value))
}

fn write_message(writer: &mut dyn Write, msg: &Value) -> io::Result<()> {
    let body = msg.to_string();
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(msg: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        write_message(&mut out, msg).unwrap();
        out
    }

    fn drive(messages: &[Value]) -> Vec<Value> {
        let mut input = Vec::new();
        for m in messages {
            input.extend(frame(m));
        }
        let mut cursor = io::Cursor::new(input);
        let mut output = Vec::new();
        assert_eq!(serve(&mut cursor, &mut output, vec!["log".into()]).unwrap(), 0);
        let mut out_cursor = io::Cursor::new(output);
        let mut replies = Vec::new();
        while let Some(msg) = read_message(&mut out_cursor).unwrap() {
            replies.push(msg);
        }
        replies
    }

    #[test]
    fn lsp_publishes_diagnostics_completions_hover_definition_references_and_rename() {
        let uri = "file:///demo.acn";
        let src = "acn 0\nColumn {\n    id: box\n    property gain: 0.5\n    Slider {\n        id: vol\n        width: 120\n        value: gain\n    }\n    Slider {\n        value: vol.value + gain\n    }\n}\n";
        let bad = "acn 0\nSlider { widht: 1 }\n";
        let replies = drive(&[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "text": src } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "textDocument/completion",
                "params": { "textDocument": { "uri": uri }, "position": { "line": 6, "character": 11 } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "textDocument/hover",
                "params": { "textDocument": { "uri": uri }, "position": { "line": 4, "character": 6 } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "textDocument/definition",
                "params": { "textDocument": { "uri": uri }, "position": { "line": 10, "character": 16 } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "textDocument/references",
                "params": { "textDocument": { "uri": uri }, "position": { "line": 7, "character": 16 } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "textDocument/rename",
                "params": { "textDocument": { "uri": uri }, "position": { "line": 7, "character": 16 }, "newName": "level" }
            }),
            json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didChange",
                "params": { "textDocument": { "uri": uri }, "contentChanges": [{ "text": bad }] }
            }),
            json!({ "jsonrpc": "2.0", "id": 7, "method": "shutdown", "params": {} }),
            json!({ "jsonrpc": "2.0", "method": "exit", "params": {} }),
        ]);

        assert!(replies[0].pointer("/result/capabilities/hoverProvider") == Some(&json!(true)));
        assert_eq!(replies[1].pointer("/params/diagnostics"), Some(&json!([])));
        let comp = replies[2]["result"].as_array().unwrap();
        assert!(comp.iter().any(|c| c["label"] == "width"));
        let hover = replies[3].pointer("/result/contents/value").and_then(Value::as_str).unwrap();
        assert!(hover.contains("Slider") && hover.contains("value"), "{hover}");
        assert_eq!(replies[4].pointer("/result/range/start/line"), Some(&json!(5)));
        let refs = replies[5]["result"].as_array().unwrap();
        assert_eq!(refs.len(), 3);
        let edits = replies[6].pointer("/result/changes/file:~1~1~1demo.acn").and_then(Value::as_array).unwrap();
        assert_eq!(edits.len(), 3);
        assert!(edits.iter().all(|e| e["newText"] == "level"));
        let bad_diags = replies[7].pointer("/params/diagnostics").and_then(Value::as_array).unwrap();
        assert_eq!(bad_diags.len(), 1);
        assert!(bad_diags[0]["message"].as_str().unwrap().contains("did you mean `width`?"));
    }
}
