use crate::entry::Entry;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeSyntax {
    pub oid: String,
    pub om_syntax: i32,
    pub single_valued: bool,
}

pub fn from_attribute_schema(entries: &[Entry]) -> BTreeMap<String, AttributeSyntax> {
    entries
        .iter()
        .filter_map(|entry| {
            let name = entry.attr("lDAPDisplayName")?;
            Some((
                name.to_ascii_lowercase(),
                AttributeSyntax {
                    oid: entry.attr("attributeSyntax")?.to_owned(),
                    om_syntax: entry.attr("oMSyntax")?.parse().unwrap_or_default(),
                    single_valued: entry
                        .attr("isSingleValued")
                        .is_some_and(|v| v.eq_ignore_ascii_case("TRUE")),
                },
            ))
        })
        .collect()
}

pub fn from_attribute_types(definitions: &[String]) -> BTreeMap<String, AttributeSyntax> {
    let parsed: Vec<(String, AttributeType)> =
        definitions.iter().filter_map(|d| parse(d)).collect();
    let mut index = HashMap::new();
    for (position, (oid, attribute)) in parsed.iter().enumerate() {
        for key in std::iter::once(oid).chain(&attribute.names) {
            index.insert(key.to_ascii_lowercase(), position);
        }
    }
    let mut result = BTreeMap::new();
    for (_, attribute) in &parsed {
        let mut current = attribute;
        for _ in 0..parsed.len() {
            if current.syntax.is_some() {
                break;
            }
            match current
                .sup
                .as_ref()
                .and_then(|sup| index.get(&sup.to_ascii_lowercase()))
            {
                Some(&parent) => current = &parsed[parent].1,
                None => break,
            }
        }
        let Some(oid) = &current.syntax else { continue };
        let syntax = AttributeSyntax {
            oid: oid.clone(),
            om_syntax: 0,
            single_valued: attribute.single_valued,
        };
        for name in &attribute.names {
            result.insert(name.to_ascii_lowercase(), syntax.clone());
        }
    }
    result
}

#[derive(Default)]
struct AttributeType {
    names: Vec<String>,
    sup: Option<String>,
    syntax: Option<String>,
    single_valued: bool,
}

#[derive(Debug, PartialEq)]
enum Token {
    Open,
    Close,
    Word(String),
}

fn parse(definition: &str) -> Option<(String, AttributeType)> {
    let mut tokens = tokenize(definition).into_iter();
    if tokens.next()? != Token::Open {
        return None;
    }
    let Some(Token::Word(oid)) = tokens.next() else {
        return None;
    };
    let mut attribute = AttributeType::default();
    while let Some(token) = tokens.next() {
        let Token::Word(keyword) = token else {
            continue;
        };
        match keyword.to_ascii_uppercase().as_str() {
            "NAME" => attribute.names = values(&mut tokens),
            "SUP" => attribute.sup = values(&mut tokens).into_iter().next(),
            "SYNTAX" => {
                attribute.syntax = values(&mut tokens)
                    .into_iter()
                    .next()
                    .map(|oid| oid.split('{').next().unwrap_or_default().to_owned())
            }
            "SINGLE-VALUE" => attribute.single_valued = true,
            "OBSOLETE" | "COLLECTIVE" | "NO-USER-MODIFICATION" => {}
            _ => {
                values(&mut tokens);
            }
        }
    }
    Some((oid, attribute))
}

fn values(tokens: &mut std::vec::IntoIter<Token>) -> Vec<String> {
    match tokens.next() {
        Some(Token::Open) => tokens
            .by_ref()
            .take_while(|token| *token != Token::Close)
            .filter_map(|token| match token {
                Token::Word(word) => Some(word),
                _ => None,
            })
            .collect(),
        Some(Token::Word(word)) => vec![word],
        _ => Vec::new(),
    }
}

fn tokenize(definition: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = definition.chars().peekable();
    while let Some(&ch) = chars.peek() {
        match ch {
            '(' => {
                chars.next();
                tokens.push(Token::Open);
            }
            ')' => {
                chars.next();
                tokens.push(Token::Close);
            }
            '\'' => {
                chars.next();
                let word: String = chars.by_ref().take_while(|&c| c != '\'').collect();
                tokens.push(Token::Word(
                    word.replace("\\27", "'")
                        .replace("\\5C", "\\")
                        .replace("\\5c", "\\"),
                ));
            }
            c if c.is_whitespace() || c == '$' => {
                chars.next();
            }
            _ => {
                let mut word = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || matches!(c, '(' | ')' | '\'' | '$') {
                        break;
                    }
                    word.push(c);
                    chars.next();
                }
                tokens.push(Token::Word(word));
            }
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(definitions: &[&str]) -> BTreeMap<String, AttributeSyntax> {
        from_attribute_types(
            &definitions
                .iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn attribute_types_resolve_names_aliases_and_sup_chain() {
        let schema = types(&[
            "( 2.5.4.41 NAME 'name' EQUALITY caseIgnoreMatch SUBSTR caseIgnoreSubstringsMatch SYNTAX 1.3.6.1.4.1.1466.115.121.1.15{32768} )",
            "( 2.5.4.3 NAME ( 'cn' 'commonName' ) DESC 'RFC4519: common name(s) for which the entity is known by' SUP name )",
            "( 2.5.18.1 NAME 'createTimestamp' DESC 'RFC4512: time which object was created' EQUALITY generalizedTimeMatch ORDERING generalizedTimeOrderingMatch SYNTAX 1.3.6.1.4.1.1466.115.121.1.24 SINGLE-VALUE NO-USER-MODIFICATION USAGE directoryOperation )",
        ]);
        let directory_string = "1.3.6.1.4.1.1466.115.121.1.15";
        assert_eq!(schema["name"].oid, directory_string);
        assert_eq!(schema["cn"].oid, directory_string);
        assert_eq!(schema["commonname"].oid, directory_string);
        assert!(!schema["cn"].single_valued);
        assert_eq!(
            schema["createtimestamp"].oid,
            "1.3.6.1.4.1.1466.115.121.1.24"
        );
        assert!(schema["createtimestamp"].single_valued);
        assert_eq!(schema["createtimestamp"].om_syntax, 0);
    }

    #[test]
    fn quoted_text_extensions_and_quoted_syntax_are_handled() {
        let schema = types(&[
            "( 1.3.6.1.4.1.99999.1 NAME 'exampleFlag' DESC 'a \\27quoted\\27 (paren) $ word' X-ORIGIN ( 'one' 'two' ) SYNTAX '1.3.6.1.4.1.1466.115.121.1.7' SINGLE-VALUE )",
            "(1.3.6.1.4.1.99999.2 NAME('tight')SYNTAX 1.3.6.1.4.1.1466.115.121.1.27)",
        ]);
        assert_eq!(schema["exampleflag"].oid, "1.3.6.1.4.1.1466.115.121.1.7");
        assert!(schema["exampleflag"].single_valued);
        assert_eq!(schema["tight"].oid, "1.3.6.1.4.1.1466.115.121.1.27");
    }

    #[test]
    fn sup_by_oid_cycles_and_unparseable_values() {
        let schema = types(&[
            "( 2.5.4.41 NAME 'name' SYNTAX 1.3.6.1.4.1.1466.115.121.1.15 )",
            "( 2.5.4.4 NAME 'sn' SUP 2.5.4.41 )",
            "( 1.1 NAME 'loopA' SUP loopB )",
            "( 1.2 NAME 'loopB' SUP loopA )",
            "( 1.3 NAME 'orphan' SUP missing )",
            "not a definition",
            "",
        ]);
        assert_eq!(schema["sn"].oid, "1.3.6.1.4.1.1466.115.121.1.15");
        assert!(!schema.contains_key("loopa"));
        assert!(!schema.contains_key("loopb"));
        assert!(!schema.contains_key("orphan"));
        assert_eq!(schema.len(), 2);
    }

    #[test]
    fn active_directory_attribute_schema() {
        let entry = Entry::new(
            "CN=When-Created,CN=Schema,DC=x".into(),
            vec![
                ("lDAPDisplayName".into(), vec!["whenCreated".into()]),
                ("attributeSyntax".into(), vec!["2.5.5.11".into()]),
                ("oMSyntax".into(), vec!["24".into()]),
                ("isSingleValued".into(), vec!["TRUE".into()]),
            ],
        );
        let incomplete = Entry::new(
            "CN=x".into(),
            vec![("lDAPDisplayName".into(), vec!["x".into()])],
        );
        let schema = from_attribute_schema(&[entry, incomplete]);
        assert_eq!(
            schema["whencreated"],
            AttributeSyntax {
                oid: "2.5.5.11".into(),
                om_syntax: 24,
                single_valued: true
            }
        );
        assert_eq!(schema.len(), 1);
    }
}
