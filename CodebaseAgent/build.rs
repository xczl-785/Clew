use fluent_syntax::{ast, parser};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
};

fn inline(
    value: &ast::InlineExpression<&str>,
    variables: &mut BTreeSet<String>,
    refs: &mut BTreeSet<String>,
) {
    match value {
        ast::InlineExpression::VariableReference { id } => {
            variables.insert(id.name.to_owned());
        }
        ast::InlineExpression::MessageReference { id, attribute } => {
            assert!(
                attribute.is_none(),
                "message attributes are not part of the product message contract"
            );
            refs.insert(id.name.to_owned());
        }
        ast::InlineExpression::TermReference {
            id,
            attribute,
            arguments,
        } => {
            assert!(
                attribute.is_none() && arguments.is_none(),
                "use plain term references and named product arguments"
            );
            refs.insert(format!("-{}", id.name));
        }
        ast::InlineExpression::Placeable { expression } => {
            expression_vars(expression, variables, refs)
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            for arg in &arguments.positional {
                inline(arg, variables, refs);
            }
            for arg in &arguments.named {
                inline(&arg.value, variables, refs);
            }
        }
        _ => {}
    }
}
fn expression_vars(
    value: &ast::Expression<&str>,
    variables: &mut BTreeSet<String>,
    refs: &mut BTreeSet<String>,
) {
    match value {
        ast::Expression::Inline(value) => inline(value, variables, refs),
        ast::Expression::Select { selector, variants } => {
            inline(selector, variables, refs);
            for variant in variants {
                pattern_vars(&variant.value, variables, refs);
            }
        }
    }
}
fn pattern_vars(
    value: &ast::Pattern<&str>,
    variables: &mut BTreeSet<String>,
    refs: &mut BTreeSet<String>,
) {
    for element in &value.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_vars(expression, variables, refs);
        }
    }
}
fn visit(
    key: &str,
    graph: &BTreeMap<String, BTreeSet<String>>,
    stack: &mut BTreeSet<String>,
    done: &mut BTreeSet<String>,
) {
    if done.contains(key) {
        return;
    }
    assert!(
        stack.insert(key.to_owned()),
        "localization reference cycle: {key}"
    );
    for next in graph.get(key).expect("localization reference exists") {
        assert!(
            graph.contains_key(next),
            "unknown localization reference {next}"
        );
        visit(next, graph, stack, done);
    }
    stack.remove(key);
    done.insert(key.to_owned());
}
fn main() {
    println!("cargo:rerun-if-changed=locales");
    let mut schema: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    let mut schema_paths = fs::read_dir("locales")
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            !name.starts_with("._") && name.ends_with(".schema.json")
        })
        .collect::<Vec<_>>();
    schema_paths.sort();
    for path in schema_paths {
        let entries: BTreeMap<String, serde_json::Value> =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for (key, value) in entries {
            if let Some(old) = schema.insert(key.clone(), value.clone()) {
                assert_eq!(old, value, "conflicting message contract: {key}");
            }
        }
    }
    let manifest: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read("locales/manifest.json").unwrap()).unwrap();
    assert!(
        manifest.iter().any(|value| value["id"] == "en"),
        "English fallback is required"
    );
    let mut defaults = BTreeSet::new();
    for locale in &manifest {
        let id = locale["id"].as_str().expect("locale id");
        let tag: unic_langid::LanguageIdentifier = id.parse().expect("valid BCP47 locale id");
        assert_eq!(tag.to_string(), id, "locale id must be canonical");
        assert_eq!(
            locale["language"].as_str(),
            Some(tag.language.as_str()),
            "registry language disagrees with tag"
        );
        assert!(
            !locale["name"]
                .as_str()
                .expect("native language name")
                .is_empty()
        );
        if locale["default"].as_bool().unwrap_or(false) {
            assert!(
                defaults.insert(tag.language.to_string()),
                "duplicate default for language"
            );
        }
        assert!(
            locale["regions"].as_array().is_some(),
            "region matching data"
        );
    }
    let mut ids = BTreeSet::new();
    let mut generated = String::from("pub mod messages { use super::{Message, Argument};\n");
    for (key, metadata) in &schema {
        assert!(
            key.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "invalid message key {key}"
        );
        // Function argument order is an API contract, independent of serde_json features.
        let args: BTreeMap<_, _> = metadata["args"]
            .as_object()
            .expect("argument contract")
            .iter()
            .collect();
        let mut parameters = Vec::new();
        let mut values = Vec::new();
        for (name, kind) in args {
            let (ty, value) = match kind.as_str().unwrap() {
                "text" => (
                    "impl Into<super::Text>",
                    format!("Argument::Text({name}.into())"),
                ),
                "number" => ("u64", format!("Argument::Number({name})")),
                _ => panic!("invalid parameter kind for {key}.{name}"),
            };
            parameters.push(format!("{name}: {ty}"));
            values.push(format!("({name:?}, {value})"));
        }
        generated.push_str(&format!(
            "pub fn {}({}) -> Message {{ Message::new({key:?}, vec![{}]) }}\n",
            key.replace('-', "_"),
            parameters.join(", "),
            values.join(", ")
        ));
    }
    generated.push_str(
        "}\npub(crate) fn bundled_resources() -> Vec<(&'static str, Vec<&'static str>)> { vec![\n",
    );
    for locale in &manifest {
        let id = locale["id"].as_str().expect("locale identifier");
        assert!(ids.insert(id), "duplicate locale {id}");
        let directory = PathBuf::from("locales").join(id);
        let mut paths = fs::read_dir(&directory)
            .expect("locale directory")
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                !path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("._")
            })
            .filter(|path| path.extension().is_some_and(|extension| extension == "ftl"))
            .collect::<Vec<_>>();
        paths.sort();
        let mut keys = BTreeSet::new();
        let mut graph = BTreeMap::new();
        let mut variables = BTreeMap::new();
        let mut included = Vec::new();
        for path in paths {
            let source = fs::read_to_string(&path).expect("UTF-8 Fluent resource");
            let resource = parser::parse(source.as_str())
                .unwrap_or_else(|(_, errors)| panic!("{}: {errors:?}", path.display()));
            for entry in resource.body {
                let (key, value) = match entry {
                    ast::Entry::Message(value) => {
                        assert!(
                            value.attributes.is_empty(),
                            "use independent semantic message keys, not attributes"
                        );
                        (
                            value.id.name.to_owned(),
                            value.value.expect("message value"),
                        )
                    }
                    ast::Entry::Term(value) => {
                        assert!(
                            value.attributes.is_empty(),
                            "term attributes are not supported"
                        );
                        (format!("-{}", value.id.name), value.value)
                    }
                    ast::Entry::Junk { .. } => panic!("invalid Fluent entry"),
                    _ => continue,
                };
                assert!(keys.insert(key.clone()), "duplicate key {id}:{key}");
                let mut vars = BTreeSet::new();
                let mut refs = BTreeSet::new();
                pattern_vars(&value, &mut vars, &mut refs);
                if !key.starts_with('-') {
                    assert!(schema.contains_key(&key), "undeclared key {id}:{key}");
                }
                variables.insert(key.clone(), vars);
                graph.insert(key, refs);
            }
            let relative = path.to_string_lossy().replace('\\', "/");
            included.push(format!(
                "include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{relative}\"))"
            ));
        }
        for key in schema.keys() {
            assert!(keys.contains(key), "missing message {id}:{key}");
        }
        let mut done = BTreeSet::new();
        for key in graph.keys() {
            visit(key, &graph, &mut BTreeSet::new(), &mut done);
        }
        fn inherited_vars(
            key: &str,
            graph: &BTreeMap<String, BTreeSet<String>>,
            variables: &BTreeMap<String, BTreeSet<String>>,
        ) -> BTreeSet<String> {
            let mut result = variables[key].clone();
            for reference in &graph[key] {
                result.extend(inherited_vars(reference, graph, variables));
            }
            result
        }
        for key in schema.keys() {
            let expected: BTreeSet<String> = schema[key]["args"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            assert_eq!(
                inherited_vars(key, &graph, &variables),
                expected,
                "parameter mismatch {id}:{key}"
            );
        }
        generated.push_str(&format!("({id:?}, vec![{}]),\n", included.join(",")));
    }
    generated.push_str("] }\n");
    generated.push_str(&format!(
        "#[cfg(test)] const MESSAGE_SCHEMA_JSON: &str = {:?};\n",
        serde_json::to_string(&schema).unwrap()
    ));
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("messages.rs"),
        generated,
    )
    .unwrap();
}
