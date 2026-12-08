"""Prepare ONLY an explicit scratch source copy for the desktop image E2E."""

import argparse
import os
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("scratch", type=Path)
args = parser.parse_args()
scratch = args.scratch.resolve(strict=True)
if (
    not (scratch / ".cba-image-qa-source").is_file()
    or any((parent / ".git").exists() for parent in (scratch, *scratch.parents))
):
    parser.error("pass a marked, separate source copy outside any Git worktree")
os.chdir(scratch)

main = Path('src/main.rs')
s=main.read_text()
needle='    let data_root = LocalDataRoot::resolve().map_err(|error| error.to_string());'
assert s.count(needle)==1
main.write_text(s.replace(needle,'''    if raw_arguments.as_slice() == ["--qa-image-fixture-identity"] {
        println!("cba-image-loopback-test-only");
        return ExitCode::SUCCESS;
    }
'''+needle))
p=Path('src/model/production.rs')
s=p.read_text()
needle='''    ) -> Self {
        let SdkModelConfig {
            provider,
            transport: config,
        } = config;
        let http_builder = || {'''
assert s.count(needle)==1
p.write_text(s.replace(needle,'''    ) -> Self {
        assert!(ProductionModelConfig::supports_user_image_route(
            config.provider, config.transport.protocol, url.as_str(), &config.transport.model_name),
            "QA fixture refuses non-fixture provider");
        let url = reqwest::Url::parse(&std::env::var("CLEW_IMAGES_QA_LOOPBACK_BASE")
            .expect("QA loopback URL required")).expect("QA valid loopback URL");
        assert!(url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
            && url.port().is_some() && url.path() == "/v1/" && url.query().is_none()
            && url.fragment().is_none() && url.username().is_empty() && url.password().is_none(),
            "QA fixture refuses off-loopback or inexact URL");
        let _ = follow_redirects;
        let follow_redirects = false;
        let SdkModelConfig {
            provider,
            transport: config,
        } = config;
        let http_builder = || {'''))
