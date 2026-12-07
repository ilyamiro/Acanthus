use acanthus_markup::Functions;
use acanthus_widgets::standard_registry;
use std::collections::BTreeSet;
use std::io::Write;

struct Words {
    components: Vec<String>,
    props: Vec<String>,
    functions: Vec<String>,
}

fn words() -> Words {
    let registry = standard_registry();
    let mut components: BTreeSet<String> = registry.names().iter().map(|n| n.to_string()).collect();
    components.extend(["Repeater", "Tween", "Spring"].map(String::from));
    let mut props = BTreeSet::new();
    for name in registry.names() {
        if let Some(c) = registry.get(name) {
            props.extend(c.props().iter().map(|p| p.name.to_string()));
        }
    }
    let mut functions: BTreeSet<String> = Functions::standard().names().into_iter().map(String::from).collect();
    functions.extend(["t", "action"].map(String::from));
    Words {
        components: components.into_iter().collect(),
        props: props.into_iter().filter(|p| !p.starts_with("on_")).collect(),
        functions: functions.into_iter().collect(),
    }
}

pub(crate) fn run(args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let [format] = args else {
        return Err("grammar takes one format: vim, textmate, tree-sitter or tree-sitter-highlights".into());
    };
    let w = words();
    let text = match format.as_str() {
        "vim" => vim(&w),
        "textmate" => textmate(&w),
        "tree-sitter" => tree_sitter(&w),
        "tree-sitter-highlights" => tree_sitter_highlights().to_owned(),
        other => {
            return Err(format!("unknown format `{other}`, use vim, textmate, tree-sitter or tree-sitter-highlights"));
        }
    };
    let _ = write!(out, "{text}");
    Ok(0)
}

fn vim(w: &Words) -> String {
    let list = |v: &[String]| v.join(" ");
    format!(
        "if exists(\"b:current_syntax\")\n  finish\nendif\n\
         syntax keyword acnKeyword acn id property Behavior on true false null\n\
         syntax keyword acnComponent {}\n\
         syntax keyword acnProp {}\n\
         syntax keyword acnFunction {}\n\
         syntax match acnHandler /\\<on_\\w\\+/\n\
         syntax match acnNumber /\\<\\d\\+\\(\\.\\d\\+\\)\\=\\>/\n\
         syntax match acnColor /#\\x\\{{3,8}}\\>/\n\
         syntax region acnString start=/\"/ skip=/\\\\\"/ end=/\"/\n\
         syntax match acnComment /\\/\\/.*$/\n\
         highlight default link acnKeyword Keyword\n\
         highlight default link acnComponent Type\n\
         highlight default link acnProp Identifier\n\
         highlight default link acnFunction Function\n\
         highlight default link acnHandler Special\n\
         highlight default link acnNumber Number\n\
         highlight default link acnColor Constant\n\
         highlight default link acnString String\n\
         highlight default link acnComment Comment\n\
         let b:current_syntax = \"acn\"\n",
        list(&w.components),
        list(&w.props),
        list(&w.functions)
    )
}

fn textmate(w: &Words) -> String {
    let alt = |v: &[String]| v.join("|");
    format!(
        "{{\n  \"scopeName\": \"source.acn\",\n  \"patterns\": [\n\
         \x20   {{ \"name\": \"comment.line.double-slash.acn\", \"match\": \"/{{2}}.*$\" }},\n\
         \x20   {{ \"name\": \"string.quoted.double.acn\", \"begin\": \"\\\"\", \"end\": \"\\\"\", \"patterns\": [{{ \"match\": \"\\\\\\\\.\" }}] }},\n\
         \x20   {{ \"name\": \"constant.other.color.acn\", \"match\": \"#[0-9a-fA-F]{{3,8}}\\\\b\" }},\n\
         \x20   {{ \"name\": \"constant.numeric.acn\", \"match\": \"\\\\b\\\\d+(\\\\.\\\\d+)?\\\\b\" }},\n\
         \x20   {{ \"name\": \"keyword.control.acn\", \"match\": \"\\\\b(acn|id|property|Behavior|on|true|false|null)\\\\b\" }},\n\
         \x20   {{ \"name\": \"entity.name.type.acn\", \"match\": \"\\\\b({})\\\\b\" }},\n\
         \x20   {{ \"name\": \"support.function.acn\", \"match\": \"\\\\b({})(?=\\\\()\" }},\n\
         \x20   {{ \"name\": \"entity.name.function.handler.acn\", \"match\": \"\\\\bon_\\\\w+\" }},\n\
         \x20   {{ \"name\": \"variable.other.property.acn\", \"match\": \"\\\\b({})(?=\\\\s*:)\" }}\n\
         \x20 ]\n}}\n",
        alt(&w.components),
        alt(&w.functions),
        alt(&w.props)
    )
}

fn tree_sitter(w: &Words) -> String {
    let quoted = |v: &[String]| v.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(", ");
    format!(
        "module.exports = grammar({{\n\
         \x20 name: 'acn',\n\
         \x20 extras: $ => [/\\s/, $.comment],\n\
         \x20 word: $ => $.identifier,\n\
         \x20 rules: {{\n\
         \x20   source_file: $ => seq(optional($.version_header), $.component),\n\
         \x20   version_header: $ => seq('acn', $.number),\n\
         \x20   component: $ => seq(field('name', $.component_name), '{{', repeat(seq($.member, optional(';'))), '}}'),\n\
         \x20   component_name: $ => choice($.known_component, /[A-Z][A-Za-z0-9_]*/),\n\
         \x20   known_component: _ => choice({}),\n\
         \x20   known_function: _ => choice({}),\n\
         \x20   member: $ => choice($.id_binding, $.property_declaration, $.behavior, $.handler, $.property_binding, $.component),\n\
         \x20   id_binding: $ => seq('id', ':', field('name', $.identifier)),\n\
         \x20   property_declaration: $ => seq('property', field('name', $.identifier), ':', field('value', $._expression)),\n\
         \x20   behavior: $ => seq('Behavior', 'on', field('property', $.identifier), '{{', $.component, '}}'),\n\
         \x20   handler: $ => seq(field('name', $.handler_name), ':', field('value', $._expression)),\n\
         \x20   property_binding: $ => seq(field('name', $.identifier), ':', field('value', $._expression)),\n\
         \x20   _expression: $ => choice(\n\
         \x20     $.ternary_expression,\n\
         \x20     $.binary_expression,\n\
         \x20     $.unary_expression,\n\
         \x20     $.call_expression,\n\
         \x20     $.index_expression,\n\
         \x20     $.member_expression,\n\
         \x20     $.list,\n\
         \x20     $.parenthesized_expression,\n\
         \x20     $.number,\n\
         \x20     $.string,\n\
         \x20     $.color,\n\
         \x20     $.boolean,\n\
         \x20     $.null,\n\
         \x20     $.identifier\n\
         \x20   ),\n\
         \x20   ternary_expression: $ => prec.right(1, seq($._expression, '?', $._expression, ':', $._expression)),\n\
         \x20   binary_expression: $ => choice(\n\
         \x20     prec.left(2, seq($._expression, '||', $._expression)),\n\
         \x20     prec.left(3, seq($._expression, '&&', $._expression)),\n\
         \x20     prec.left(4, seq($._expression, choice('==', '!='), $._expression)),\n\
         \x20     prec.left(5, seq($._expression, choice('<', '<=', '>', '>='), $._expression)),\n\
         \x20     prec.left(6, seq($._expression, choice('+', '-'), $._expression)),\n\
         \x20     prec.left(7, seq($._expression, choice('*', '/', '%'), $._expression))\n\
         \x20   ),\n\
         \x20   unary_expression: $ => prec(8, seq(choice('-', '!'), $._expression)),\n\
         \x20   call_expression: $ => prec(9, seq(field('function', choice($.known_function, $.identifier)), '(', optional(seq($._expression, repeat(seq(',', $._expression)), optional(','))), ')')),\n\
         \x20   index_expression: $ => prec(9, seq($._expression, '[', $._expression, ']')),\n\
         \x20   member_expression: $ => prec.left(9, seq($._expression, '.', field('property', $.identifier))),\n\
         \x20   list: $ => seq('[', optional(seq($._expression, repeat(seq(',', $._expression)), optional(','))), ']'),\n\
         \x20   parenthesized_expression: $ => seq('(', $._expression, ')'),\n\
         \x20   handler_name: _ => /on_[A-Za-z0-9_]+/,\n\
         \x20   identifier: _ => /[a-z_][A-Za-z0-9_]*/,\n\
         \x20   number: _ => /(\\d+(\\.\\d+)?|\\.\\d+)([eE][+-]?\\d+)?/,\n\
         \x20   color: _ => /#[0-9a-fA-F]{{3,8}}/,\n\
         \x20   boolean: _ => choice('true', 'false'),\n\
         \x20   null: _ => 'null',\n\
         \x20   string: _ => seq('\"', repeat(choice(/[^\"\\\\\\n]+/, /\\\\([\"\\\\nt]|u\\{{[0-9a-fA-F]+\\}})/)), '\"'),\n\
         \x20   comment: _ => token(choice(seq('/', '/', /.*/), seq('/', '*', /[^*]*\\*+([^/*][^*]*\\*+)*/, '/')))\n\
         \x20 }}\n\
         }});\n",
        quoted(&w.components),
        quoted(&w.functions)
    )
}

fn tree_sitter_highlights() -> &'static str {
    "[\"acn\" \"id\" \"property\" \"Behavior\" \"on\"] @keyword\n\
     (boolean) @constant.builtin\n\
     (null) @constant.builtin\n\
     (known_component) @type.builtin\n\
     (component_name) @type\n\
     (known_function) @function.builtin\n\
     (call_expression function: (identifier) @function)\n\
     (handler_name) @function.method\n\
     (id_binding name: (identifier) @variable.special)\n\
     (property_declaration name: (identifier) @property)\n\
     (property_binding name: (identifier) @property)\n\
     (behavior property: (identifier) @property)\n\
     (member_expression property: (identifier) @property)\n\
     (number) @number\n\
     (color) @constant\n\
     (string) @string\n\
     (comment) @comment\n\
     [\"{\" \"}\" \"(\" \")\" \"[\" \"]\"] @punctuation.bracket\n\
     [\":\" \";\" \",\" \".\"] @punctuation.delimiter\n\
     [\"?\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \"<=\" \">\" \">=\" \"&&\" \"||\" \"!\"] @operator\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammars_list_the_registry_vocabulary() {
        let w = words();
        assert!(w.components.contains(&"Slider".to_string()) && w.components.contains(&"Repeater".to_string()));
        assert!(w.props.contains(&"value".to_string()) && !w.props.iter().any(|p| p.starts_with("on_")));
        for text in [vim(&w), textmate(&w), tree_sitter(&w)] {
            assert!(text.contains("Slider") && text.contains("fmt_time") && text.contains("Behavior"));
        }
    }

    #[test]
    fn tree_sitter_output_defines_acn_rules_and_precedence() {
        let mut out = Vec::new();
        assert_eq!(run(&["tree-sitter".into()], &mut out).unwrap(), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("name: 'acn'"));
        assert!(text.contains("version_header:"));
        assert!(text.contains("ternary_expression:"));
        assert!(text.contains("binary_expression:"));
        assert!(text.contains("known_component:"));
        assert!(text.contains("known_function:"));
    }

    #[test]
    fn tree_sitter_highlights_reference_defined_grammar_rules() {
        let mut out = Vec::new();
        assert_eq!(run(&["tree-sitter-highlights".into()], &mut out).unwrap(), 0);
        let highlights = String::from_utf8(out).unwrap();
        let grammar = tree_sitter(&words());
        for rule in [
            "boolean",
            "null",
            "known_component",
            "component_name",
            "known_function",
            "call_expression",
            "handler_name",
            "id_binding",
            "property_declaration",
            "property_binding",
            "behavior",
            "member_expression",
            "number",
            "color",
            "string",
            "comment",
        ] {
            assert!(highlights.contains(&format!("({rule}")), "missing {rule} in highlights");
            assert!(grammar.contains(&format!("{rule}:")), "missing {rule} in grammar");
        }
    }

    #[test]
    fn textmate_output_keeps_regex_braces() {
        let text = textmate(&words());
        assert!(text.contains("\"/{2}.*$\"") && text.contains("{3,8}"));
    }

    #[test]
    fn unknown_formats_are_usage_errors() {
        let mut out = Vec::new();
        assert!(run(&["emacs".into()], &mut out).is_err());
        assert!(run(&[], &mut out).is_err());
    }
}
