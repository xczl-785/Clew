//! Only global prefix flags are consumed; command arguments remain opaque.
use crate::i18n::{Message, messages};

#[derive(Default, Debug, PartialEq, Eq)]
pub struct GlobalOptions {
    pub language: Option<String>,
    pub log_filter: Option<String>,
}

pub fn parse_prefix(arguments: &mut Vec<String>) -> Result<GlobalOptions, Message> {
    let mut options = GlobalOptions::default();
    let mut index = 0;
    while let Some(flag) = arguments.get(index) {
        if !matches!(flag.as_str(), "--lang" | "--log-filter") {
            break;
        }
        let value = arguments
            .get(index + 1)
            .filter(|value| !value.is_empty() && !value.starts_with("--"))
            .ok_or_else(|| messages::language_prefix_value_required(flag))?;
        let destination = if flag == "--lang" {
            &mut options.language
        } else {
            &mut options.log_filter
        };
        if destination
            .as_ref()
            .is_some_and(|previous| previous != value)
        {
            return Err(messages::language_prefix_conflict(flag));
        }
        *destination = Some(value.clone());
        index += 2;
    }
    arguments.drain(..index);
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_parsing_does_not_swallow_values_inside_command_arguments() {
        let mut args = [
            "--lang",
            "en",
            "--log-filter",
            "codebase_agent=info",
            "tui",
            "--repo",
            "--lang",
        ]
        .map(str::to_owned)
        .to_vec();
        let options = parse_prefix(&mut args).unwrap();
        assert_eq!(options.language.as_deref(), Some("en"));
        assert_eq!(args, ["tui", "--repo", "--lang"]);
        assert!(parse_prefix(&mut vec!["--lang".into()]).is_err());
        assert!(
            parse_prefix(
                &mut ["--lang", "en", "--lang", "zh-Hant"]
                    .map(str::to_owned)
                    .to_vec()
            )
            .is_err()
        );
    }
}
