//! Host environment for authorized command children, with credentials removed.
use crate::child_environment_filter::allowed_environment_key;

pub(crate) fn inherited() -> Vec<String> {
    filtered(
        std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))),
    )
}

fn filtered(entries: impl IntoIterator<Item = (String, String)>) -> Vec<String> {
    entries
        .into_iter()
        .filter(|(key, value)| allowed_environment_key(key) && !value.contains('\0'))
        .map(|(key, value)| format!("{key}={value}"))
        .collect()
}

#[cfg(windows)]
pub(crate) fn set(entries: &mut Vec<String>, key: &str, value: &str) {
    entries.retain(|entry| {
        entry
            .split_once('=')
            .is_none_or(|(name, _)| !name.eq_ignore_ascii_case(key))
    });
    entries.push(format!("{key}={value}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_only_sensitive_names_and_preserves_proxy_values() {
        let env = filtered([
            ("OPENAI_API_KEY".into(), "not-real".into()),
            ("CARGO_HOME".into(), "/tools/cargo".into()),
            ("HTTPS_PROXY".into(), "http://proxy.test:7890".into()),
        ]);
        assert_eq!(
            env,
            [
                "CARGO_HOME=/tools/cargo",
                "HTTPS_PROXY=http://proxy.test:7890"
            ]
        );
    }
    #[cfg(windows)]
    #[test]
    fn computed_proxy_overrides_all_case_variants() {
        let mut env = vec![
            "https_proxy=old".into(),
            "HTTPS_PROXY=old2".into(),
            "PATH=ok".into(),
        ];
        set(&mut env, "HTTPS_PROXY", "http://proxy.test:7890");
        assert_eq!(env, ["PATH=ok", "HTTPS_PROXY=http://proxy.test:7890"]);
    }
}
