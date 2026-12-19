//! Step parameters (docs/design/compiler.md §4): what a spec declares, how
//! a canvas value is checked against it, and how a resolved value becomes
//! words in `ext.args`.
//!
//! A parameter is read from spec JSON in two stages. serde first fills
//! [`RawParam`], a flat struct with every field any type might use, then
//! `TryFrom<RawParam>` checks that the fields fit the type and builds the
//! typed [`ParamSpec`]. `#[serde(try_from = "RawParam")]` wires the two
//! together, so a `ParamSpec` that exists has already passed every check:
//! code that holds one never has to ask "is the default valid?".

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

/// One parameter a node spec declares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawParam", into = "RawParam")]
pub struct ParamSpec {
    /// Key in the canvas's `params`, e.g. `kmers`.
    pub name: String,
    /// What the inspector's form shows, e.g. "K-mer length".
    pub label: String,
    /// One or two sentences a scientist can act on.
    pub help: String,
    /// The tool's flag, e.g. `--kmers`. Every batch step's parameter has
    /// one (the library loader checks); a parameter that isn't passed to a
    /// tool, such as a Reference step's genome, has none.
    pub arg: Option<String>,
    pub kind: ParamKind,
}

/// The parameter's type, with the rules and default that go with it.
///
/// `f64` (in `Number`) has no total equality (`NaN != NaN`), so this type,
/// and every type holding it, derives `PartialEq` but not `Eq`.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamKind {
    Integer {
        default: i64,
        min: Option<i64>,
        max: Option<i64>,
    },
    Number {
        default: f64,
        min: Option<f64>,
        max: Option<f64>,
    },
    Boolean {
        default: bool,
    },
    Choice {
        default: String,
        choices: Vec<String>,
        /// What the form shows for a value, where it isn't the value
        /// itself: `ensembl_grch38_113` → "Human GRCh38 (Ensembl 113)".
        /// Empty when the values speak for themselves.
        labels: BTreeMap<String, String>,
    },
    Text {
        default: String,
        max_length: usize,
    },
}

/// A checked value, ready to be written as arguments.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamValue {
    Integer(i64),
    Number(f64),
    Boolean(bool),
    /// A choice or a text value.
    Text(String),
}

/// Why a value doesn't fit its parameter, said for a person
/// ("must be at most 10").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidValue(pub String);

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl ParamSpec {
    pub fn default_value(&self) -> ParamValue {
        match &self.kind {
            ParamKind::Integer { default, .. } => ParamValue::Integer(*default),
            ParamKind::Number { default, .. } => ParamValue::Number(*default),
            ParamKind::Boolean { default } => ParamValue::Boolean(*default),
            ParamKind::Choice { default, .. } | ParamKind::Text { default, .. } => {
                ParamValue::Text(default.clone())
            }
        }
    }

    /// Check a canvas value (JSON) against this parameter.
    pub fn check(&self, value: &Value) -> Result<ParamValue, InvalidValue> {
        let invalid = |reason: String| Err(InvalidValue(reason));
        match &self.kind {
            ParamKind::Integer { min, max, .. } => {
                let Some(number) = value.as_i64() else {
                    return invalid("must be a whole number".to_string());
                };
                check_bounds(number, *min, *max)?;
                Ok(ParamValue::Integer(number))
            }
            ParamKind::Number { min, max, .. } => {
                let Some(number) = value.as_f64() else {
                    return invalid("must be a number".to_string());
                };
                check_bounds(number, *min, *max)?;
                Ok(ParamValue::Number(number))
            }
            ParamKind::Boolean { .. } => match value.as_bool() {
                Some(flag) => Ok(ParamValue::Boolean(flag)),
                None => invalid("must be true or false".to_string()),
            },
            ParamKind::Choice { choices, .. } => match value.as_str() {
                Some(text) if choices.iter().any(|choice| choice == text) => {
                    Ok(ParamValue::Text(text.to_string()))
                }
                _ => invalid(format!("must be one of {}", choices.join(", "))),
            },
            ParamKind::Text { max_length, .. } => {
                let Some(text) = value.as_str() else {
                    return invalid("must be text".to_string());
                };
                if text.chars().count() > *max_length {
                    return invalid(format!("must be at most {max_length} characters"));
                }
                if let Some(bad) = text.chars().find(|&c| !is_safe_text_char(c)) {
                    return invalid(format!(
                        "can't contain `{bad}`: only letters, digits, spaces and _ . , : + -"
                    ));
                }
                Ok(ParamValue::Text(text.to_string()))
            }
        }
    }

    /// The words this value adds to `ext.args`, or `None` when it adds
    /// none (`false`, or empty text). The value must have come from
    /// [`ParamSpec::check`] or [`ParamSpec::default_value`].
    pub fn arg_words(&self, value: &ParamValue) -> Option<String> {
        // `?` works on an `Option` too: no flag, no words.
        let arg = self.arg.as_ref()?;
        match value {
            ParamValue::Integer(number) => Some(format!("{arg} {number}")),
            ParamValue::Number(number) => Some(format!("{arg} {number}")),
            ParamValue::Boolean(true) => Some(arg.clone()),
            ParamValue::Boolean(false) => None,
            ParamValue::Text(text) if text.is_empty() => None,
            // Choices are plain words (checked when the spec loads), so
            // only free text needs quotes. `check` already refused every
            // character that means something to the shell inside quotes.
            ParamValue::Text(text) => match self.kind {
                ParamKind::Text { .. } => Some(format!("{arg} '{text}'")),
                _ => Some(format!("{arg} {text}")),
            },
        }
    }
}

/// Characters free text may contain. `ext.args` is pasted into the
/// module's shell script, so anything else (quotes, `$`, backticks,
/// backslashes, `;`, newlines) could end the quoting and run a command.
/// `char::is_alphanumeric` also accepts letters like `é` and `µ`, which
/// mean nothing to the shell.
fn is_safe_text_char(c: char) -> bool {
    c.is_alphanumeric() || " _.,:+-".contains(c)
}

/// Flags and choices are single words: letters, digits and `_ . : + -`
/// (no spaces, no quoting needed).
fn is_plain_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.:+-".contains(c))
}

/// `T: PartialOrd + Display` lets one function check both `i64` and `f64`
/// bounds: anything that can be compared and printed.
fn check_bounds<T: PartialOrd + fmt::Display + Copy>(
    value: T,
    min: Option<T>,
    max: Option<T>,
) -> Result<(), InvalidValue> {
    if let Some(min) = min
        && value < min
    {
        return Err(InvalidValue(format!("must be at least {min}")));
    }
    if let Some(max) = max
        && value > max
    {
        return Err(InvalidValue(format!("must be at most {max}")));
    }
    Ok(())
}

// ---- Reading and writing spec JSON ----

/// The JSON shape of a parameter: every field any type might use.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawParam {
    name: String,
    label: String,
    help: String,
    #[serde(rename = "type")]
    ty: ParamType,
    default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choices: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    labels: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arg: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ParamType {
    Integer,
    Number,
    Boolean,
    Choice,
    Text,
}

impl TryFrom<RawParam> for ParamSpec {
    type Error = String;

    fn try_from(raw: RawParam) -> Result<ParamSpec, String> {
        let name = raw.name.clone();
        // `.map_err(...)` turns the inner error into this function's error
        // type, and `?` returns it early.
        build(raw).map_err(|reason| format!("parameter `{name}`: {reason}"))
    }
}

fn build(raw: RawParam) -> Result<ParamSpec, String> {
    if !is_identifier(&raw.name) {
        return Err("names are letters, digits and underscores, starting with a letter".into());
    }
    if raw.label.trim().is_empty() || raw.help.trim().is_empty() {
        return Err("needs a label and help text".into());
    }
    if let Some(arg) = &raw.arg
        && (!arg.starts_with('-') || !is_plain_word(arg))
    {
        return Err(format!("`{arg}` is not a flag like --kmers"));
    }
    if raw.ty != ParamType::Choice && raw.labels.is_some() {
        return Err(format!(
            "`labels` doesn't apply to a {:?} parameter",
            raw.ty
        ));
    }
    let unused = |field: &str, present: bool| {
        if present {
            Err(format!(
                "`{field}` doesn't apply to a {:?} parameter",
                raw.ty
            ))
        } else {
            Ok(())
        }
    };

    let kind = match raw.ty {
        ParamType::Integer => {
            unused("choices", raw.choices.is_some())?;
            unused("max_length", raw.max_length.is_some())?;
            let whole = |number: &Number| {
                number
                    .as_i64()
                    .ok_or_else(|| format!("{number} is not a whole number"))
            };
            ParamKind::Integer {
                default: 0,
                min: raw.min.as_ref().map(whole).transpose()?,
                max: raw.max.as_ref().map(whole).transpose()?,
            }
        }
        ParamType::Number => {
            unused("choices", raw.choices.is_some())?;
            unused("max_length", raw.max_length.is_some())?;
            ParamKind::Number {
                default: 0.0,
                min: raw.min.as_ref().and_then(Number::as_f64),
                max: raw.max.as_ref().and_then(Number::as_f64),
            }
        }
        ParamType::Boolean => {
            unused("min", raw.min.is_some())?;
            unused("max", raw.max.is_some())?;
            unused("choices", raw.choices.is_some())?;
            unused("max_length", raw.max_length.is_some())?;
            ParamKind::Boolean { default: false }
        }
        ParamType::Choice => {
            unused("min", raw.min.is_some())?;
            unused("max", raw.max.is_some())?;
            unused("max_length", raw.max_length.is_some())?;
            let choices = raw.choices.clone().unwrap_or_default();
            if choices.is_empty() {
                return Err("a choice needs a non-empty `choices` list".into());
            }
            if let Some(bad) = choices.iter().find(|choice| !is_plain_word(choice)) {
                return Err(format!(
                    "choice `{bad}` must be one word of letters, digits and _ . : + -"
                ));
            }
            let labels = raw.labels.clone().unwrap_or_default();
            if let Some(value) = labels.keys().find(|value| !choices.contains(value)) {
                return Err(format!("`labels` names `{value}`, which is not a choice"));
            }
            if labels.values().any(|label| label.trim().is_empty()) {
                return Err("a label in `labels` is empty".into());
            }
            ParamKind::Choice {
                default: String::new(),
                choices,
                labels,
            }
        }
        ParamType::Text => {
            unused("min", raw.min.is_some())?;
            unused("max", raw.max.is_some())?;
            unused("choices", raw.choices.is_some())?;
            let Some(max_length) = raw.max_length else {
                return Err("text needs `max_length`".into());
            };
            ParamKind::Text {
                default: String::new(),
                max_length,
            }
        }
    };

    let inverted = match &kind {
        ParamKind::Integer {
            min: Some(min),
            max: Some(max),
            ..
        } => min > max,
        ParamKind::Number {
            min: Some(min),
            max: Some(max),
            ..
        } => min > max,
        _ => false,
    };
    if inverted {
        return Err("`min` is greater than `max`".into());
    }

    // Check the default with the same rules as a canvas value, then put
    // it in place of the placeholder above.
    let mut spec = ParamSpec {
        name: raw.name,
        label: raw.label,
        help: raw.help,
        arg: raw.arg,
        kind,
    };
    let default = spec
        .check(&raw.default)
        .map_err(|reason| format!("default {} {reason}", raw.default))?;
    match (&mut spec.kind, default) {
        (ParamKind::Integer { default, .. }, ParamValue::Integer(value)) => *default = value,
        (ParamKind::Number { default, .. }, ParamValue::Number(value)) => *default = value,
        (ParamKind::Boolean { default }, ParamValue::Boolean(value)) => *default = value,
        (ParamKind::Choice { default, .. }, ParamValue::Text(value))
        | (ParamKind::Text { default, .. }, ParamValue::Text(value)) => *default = value,
        _ => unreachable!("check returns the value type of its kind"),
    }
    Ok(spec)
}

impl From<ParamSpec> for RawParam {
    fn from(spec: ParamSpec) -> RawParam {
        let mut raw = RawParam {
            name: spec.name,
            label: spec.label,
            help: spec.help,
            ty: ParamType::Boolean,
            default: Value::Null,
            min: None,
            max: None,
            choices: None,
            max_length: None,
            labels: None,
            arg: spec.arg,
        };
        match spec.kind {
            ParamKind::Integer { default, min, max } => {
                raw.ty = ParamType::Integer;
                raw.default = default.into();
                raw.min = min.map(Number::from);
                raw.max = max.map(Number::from);
            }
            ParamKind::Number { default, min, max } => {
                raw.ty = ParamType::Number;
                raw.default = default.into();
                raw.min = min.and_then(Number::from_f64);
                raw.max = max.and_then(Number::from_f64);
            }
            ParamKind::Boolean { default } => {
                raw.ty = ParamType::Boolean;
                raw.default = default.into();
            }
            ParamKind::Choice {
                default,
                choices,
                labels,
            } => {
                raw.ty = ParamType::Choice;
                raw.default = default.into();
                raw.choices = Some(choices);
                raw.labels = (!labels.is_empty()).then_some(labels);
            }
            ParamKind::Text {
                default,
                max_length,
            } => {
                raw.ty = ParamType::Text;
                raw.default = default.into();
                raw.max_length = Some(max_length);
            }
        }
        raw
    }
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn param(json: Value) -> Result<ParamSpec, String> {
        serde_json::from_value(json).map_err(|err| err.to_string())
    }

    fn kmers() -> ParamSpec {
        param(json!({
            "name": "kmers", "label": "K-mer length", "help": "Length of k-mers.",
            "type": "integer", "default": 7, "min": 2, "max": 10, "arg": "--kmers",
        }))
        .unwrap()
    }

    fn title() -> ParamSpec {
        param(json!({
            "name": "title", "label": "Title", "help": "Report title.",
            "type": "text", "default": "", "max_length": 20, "arg": "--title",
        }))
        .unwrap()
    }

    #[test]
    fn parses_each_type() {
        assert_eq!(
            kmers().kind,
            ParamKind::Integer {
                default: 7,
                min: Some(2),
                max: Some(10)
            }
        );
        let cutoff = param(json!({
            "name": "cutoff", "label": "Cutoff", "help": "Adjusted p-value cutoff.",
            "type": "number", "default": 0.05, "min": 0, "max": 1, "arg": "--alpha",
        }))
        .unwrap();
        assert_eq!(cutoff.default_value(), ParamValue::Number(0.05));
        let mode = param(json!({
            "name": "mode", "label": "Mode", "help": "How to count.",
            "type": "choice", "default": "fast", "choices": ["fast", "exact"], "arg": "--mode",
        }))
        .unwrap();
        assert_eq!(mode.default_value(), ParamValue::Text("fast".to_string()));
        let flag = param(json!({
            "name": "nogroup", "label": "No grouping", "help": "Show every base.",
            "type": "boolean", "default": false, "arg": "--nogroup",
        }))
        .unwrap();
        assert_eq!(flag.default_value(), ParamValue::Boolean(false));
    }

    #[test]
    fn round_trips_through_json() {
        // Specs are stored as JSON in the database and read back.
        for spec in [kmers(), title()] {
            let json = serde_json::to_value(&spec).unwrap();
            assert_eq!(param(json).unwrap(), spec);
        }
        assert_eq!(
            serde_json::to_value(kmers()).unwrap(),
            json!({
                "name": "kmers", "label": "K-mer length", "help": "Length of k-mers.",
                "type": "integer", "default": 7, "min": 2, "max": 10, "arg": "--kmers",
            })
        );
    }

    #[test]
    fn rejects_bad_specs() {
        let base = json!({
            "name": "kmers", "label": "K-mer length", "help": "Length of k-mers.",
            "type": "integer", "default": 7, "arg": "--kmers",
        });
        let with = |field: &str, value: Value| {
            let mut json = base.clone();
            json[field] = value;
            param(json).unwrap_err()
        };
        assert!(with("default", json!(1.5)).contains("default 1.5 must be a whole number"));
        assert!(with("min", json!(8)).contains("default 7 must be at least 8"));
        assert!(with("max", json!(2.5)).contains("2.5 is not a whole number"));
        assert!(with("choices", json!(["a"])).contains("`choices` doesn't apply"));
        assert!(with("arg", json!("--k; rm")).contains("is not a flag"));
        assert!(with("arg", json!("kmers")).contains("is not a flag"));
        assert!(with("name", json!("2k")).contains("names are letters"));
        assert!(with("help", json!(" ")).contains("needs a label and help"));
        assert!(with("units", json!("bp")).contains("unknown field `units`"));

        let mut bounds = base.clone();
        bounds["min"] = json!(9);
        bounds["max"] = json!(3);
        assert!(
            param(bounds)
                .unwrap_err()
                .contains("`min` is greater than `max`")
        );

        let choice = json!({
            "name": "mode", "label": "Mode", "help": "How.",
            "type": "choice", "default": "a", "choices": ["a", "b c"], "arg": "--mode",
        });
        assert!(
            param(choice)
                .unwrap_err()
                .contains("choice `b c` must be one word")
        );
        let text = json!({
            "name": "t", "label": "T", "help": "T.", "type": "text", "default": "", "arg": "--t",
        });
        assert!(param(text).unwrap_err().contains("text needs `max_length`"));
    }

    #[test]
    fn choices_can_have_labels() {
        let genome = json!({
            "name": "genome", "label": "Genome", "help": "Which one.",
            "type": "choice", "default": "grch38", "choices": ["grch38", "test"],
            "labels": { "grch38": "Human GRCh38" },
        });
        let spec = param(genome.clone()).unwrap();
        let ParamKind::Choice { labels, .. } = &spec.kind else {
            panic!("a choice");
        };
        assert_eq!(labels["grch38"], "Human GRCh38");
        assert_eq!(spec.arg, None);
        // Round trip: labels kept, the missing `arg` still missing.
        assert_eq!(serde_json::to_value(&spec).unwrap(), genome);
        // No flag means no words in `ext.args`.
        assert_eq!(spec.arg_words(&ParamValue::Text("test".into())), None);

        let mut stray = genome.clone();
        stray["labels"] = json!({ "grcm39": "Mouse" });
        assert!(
            param(stray)
                .unwrap_err()
                .contains("names `grcm39`, which is not a choice")
        );
        let mut blank = genome;
        blank["labels"] = json!({ "test": " " });
        assert!(param(blank).unwrap_err().contains("is empty"));
        let integer = json!({
            "name": "k", "label": "K", "help": "K.", "type": "integer", "default": 1,
            "labels": { "1": "one" }, "arg": "-k",
        });
        assert!(
            param(integer)
                .unwrap_err()
                .contains("`labels` doesn't apply")
        );
    }

    #[test]
    fn checks_values() {
        let kmers = kmers();
        assert_eq!(kmers.check(&json!(9)), Ok(ParamValue::Integer(9)));
        assert_eq!(kmers.check(&json!(11)).unwrap_err().0, "must be at most 10");
        assert_eq!(kmers.check(&json!(1)).unwrap_err().0, "must be at least 2");
        assert_eq!(
            kmers.check(&json!("9")).unwrap_err().0,
            "must be a whole number"
        );

        let title = title();
        assert_eq!(
            title.check(&json!("Gut samples, run 2")),
            Ok(ParamValue::Text("Gut samples, run 2".to_string()))
        );
        assert_eq!(
            title.check(&json!("x".repeat(21))).unwrap_err().0,
            "must be at most 20 characters"
        );
        for unsafe_text in ["x'; rm -rf ~", "$HOME", "`id`", "a\\b", "a\nb", "a\"b"] {
            let err = title.check(&json!(unsafe_text)).unwrap_err().0;
            assert!(err.starts_with("can't contain"), "{unsafe_text}: {err}");
        }
    }

    #[test]
    fn writes_arguments() {
        let kmers = kmers();
        assert_eq!(
            kmers.arg_words(&ParamValue::Integer(9)).as_deref(),
            Some("--kmers 9")
        );
        let title = title();
        assert_eq!(
            title
                .arg_words(&ParamValue::Text("Gut samples".to_string()))
                .as_deref(),
            Some("--title 'Gut samples'")
        );
        assert_eq!(title.arg_words(&ParamValue::Text(String::new())), None);
        let flag = param(json!({
            "name": "nogroup", "label": "No grouping", "help": "Show every base.",
            "type": "boolean", "default": false, "arg": "--nogroup",
        }))
        .unwrap();
        assert_eq!(
            flag.arg_words(&ParamValue::Boolean(true)).as_deref(),
            Some("--nogroup")
        );
        assert_eq!(flag.arg_words(&ParamValue::Boolean(false)), None);
        let cutoff = param(json!({
            "name": "cutoff", "label": "Cutoff", "help": "Cutoff.",
            "type": "number", "default": 0.05, "arg": "--alpha",
        }))
        .unwrap();
        assert_eq!(
            cutoff.arg_words(&ParamValue::Number(0.00001)).as_deref(),
            Some("--alpha 0.00001")
        );
    }
}
