pub mod windows;

#[cfg(test)]
mod tests {
    use serde_json::Value;

    const FORBIDDEN_PERMISSIONS: &[&str] = &[
        "opener:default",
        "opener:allow-reveal-item-in-dir",
        "opener:allow-open-path",
        "opener:allow-default-urls",
        "autostart:default",
        "global-shortcut:default",
    ];

    #[test]
    fn main_window_capabilities_enforce_least_privilege_opener_scope() {
        let capability: Value =
            serde_json::from_str(include_str!("../../capabilities/default.json"))
                .expect("capabilities/default.json must be valid JSON");

        let windows = capability["windows"]
            .as_array()
            .expect("capabilities/default.json must define a windows array");
        assert_eq!(
            windows,
            &[Value::String("main".to_string())],
            "capabilities/default.json must only target the main window"
        );

        let permissions = capability["permissions"]
            .as_array()
            .expect("capabilities/default.json must define a permissions array");

        let mut scoped_open_url_entries: Option<&Vec<Value>> = None;

        for perm in permissions {
            let identifier = match perm {
                Value::String(id) => id.as_str(),
                Value::Object(map) => map
                    .get("identifier")
                    .and_then(Value::as_str)
                    .expect("object permission must have a string identifier"),
                other => panic!("unexpected permission entry: {other}"),
            };

            assert!(
                !FORBIDDEN_PERMISSIONS.contains(&identifier),
                "forbidden over-broad permission found in capabilities/default.json: {identifier}"
            );

            if identifier == "opener:allow-open-url" {
                let map = perm
                    .as_object()
                    .expect("opener:allow-open-url must be a scoped permission object");
                let allow = map
                    .get("allow")
                    .and_then(Value::as_array)
                    .expect("opener:allow-open-url must define an allow array");
                scoped_open_url_entries = Some(allow);
            }
        }

        let allow = scoped_open_url_entries
            .expect("capabilities/default.json must include a scoped opener:allow-open-url entry");
        assert!(
            !allow.is_empty(),
            "opener:allow-open-url allow list must not be empty"
        );

        for entry in allow {
            let map = entry
                .as_object()
                .expect("each opener:allow-open-url allow entry must be an object");
            let url = map
                .get("url")
                .and_then(Value::as_str)
                .expect("each opener:allow-open-url allow entry must have a string url");
            assert!(
                url.starts_with("https://"),
                "opener:allow-open-url entry must use https://, got: {url}"
            );
            assert!(
                !url.contains('*'),
                "opener:allow-open-url entry must not contain '*' wildcard, got: {url}"
            );
            assert!(
                !map.contains_key("app"),
                "opener:allow-open-url entry must not set 'app' (OS default browser only), got: {entry}"
            );
        }
    }

    #[test]
    fn main_window_config_enables_html5_drag_and_disables_browser_chrome() {
        let conf: Value = serde_json::from_str(include_str!("../../tauri.conf.json"))
            .expect("tauri.conf.json must be valid JSON");

        let main_win = conf["app"]["windows"]
            .as_array()
            .and_then(|arr| arr.iter().find(|w| w["label"] == "main"))
            .expect("tauri.conf.json must define a main window");

        assert_eq!(
            main_win["dragDropEnabled"],
            Value::Bool(false),
            "dragDropEnabled must be false so WebView2 HTML5 queue drag-and-drop works on Windows"
        );
        assert_eq!(
            main_win["zoomHotkeysEnabled"],
            Value::Bool(false),
            "zoomHotkeysEnabled must be false so Bragi uiZoom owns zoom behavior"
        );
        assert_eq!(
            main_win["browserExtensionsEnabled"],
            Value::Bool(false),
            "browserExtensionsEnabled must be false on main WebView2 window"
        );
    }

    #[test]
    fn github_workflows_pin_all_actions_to_full_commit_shas() {
        let workflows = [
            (
                ".github/workflows/ci.yml",
                include_str!("../../../.github/workflows/ci.yml"),
                6usize,
            ),
            (
                ".github/workflows/release.yml",
                include_str!("../../../.github/workflows/release.yml"),
                7usize,
            ),
        ];

        for (path, content, min_uses) in workflows {
            let mut uses_count = 0usize;

            for (line_idx, raw_line) in content.lines().enumerate() {
                let trimmed = raw_line.trim();
                let Some(rest) = trimmed
                    .strip_prefix("uses:")
                    .or_else(|| trimmed.strip_prefix("- uses:"))
                else {
                    continue;
                };

                uses_count += 1;

                let value = rest.split('#').next().unwrap_or("").trim();
                let (_action, reference) = value.split_once('@').unwrap_or_else(|| {
                    panic!(
                        "{path}:{} `uses:` entry must specify `@<40-char-sha>`, got: {value}",
                        line_idx + 1
                    )
                });

                assert_eq!(
                    reference.len(),
                    40,
                    "{path}:{} action ref must be a 40-char commit SHA, got: {value}",
                    line_idx + 1
                );
                assert!(
                    reference
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                    "{path}:{} action ref must be a lowercase 40-char hex commit SHA, got: {value}",
                    line_idx + 1
                );
            }

            assert!(
                uses_count >= min_uses,
                "{path} expected at least {min_uses} `uses:` entries, found {uses_count}"
            );
        }
    }

    fn contains_uncommented(content: &str, needle: &str) -> bool {
        content
            .lines()
            .any(|line| line.split('#').next().unwrap_or("").contains(needle))
    }

    fn strip_yaml_key<'a>(trimmed: &'a str, indent: usize, key: &str) -> Option<(usize, &'a str)> {
        if let Some(rest) = trimmed.strip_prefix(key) {
            return Some((indent, rest));
        }
        let after_dash = trimmed.strip_prefix('-')?;
        let after_ws = after_dash.trim_start();
        let ws_len = after_dash.len() - after_ws.len();
        if ws_len == 0 {
            return None;
        }
        after_ws
            .strip_prefix(key)
            .map(|rest| (indent + 1 + ws_len, rest))
    }

    fn validate_workflow_hardening(
        workflows: &[(&str, &str)],
        release_yml: &str,
    ) -> Result<(), String> {
        for &(path, content) in workflows {
            let lines: Vec<&str> = content.lines().collect();
            let mut checkout_count = 0usize;

            for (idx, raw_line) in lines.iter().enumerate() {
                let trimmed = raw_line.trim();
                let Some(rest) = trimmed
                    .strip_prefix("uses:")
                    .or_else(|| trimmed.strip_prefix("- uses:"))
                else {
                    continue;
                };

                if !rest.trim_start().starts_with("actions/checkout@") {
                    continue;
                }

                checkout_count += 1;
                let has_persist_false = lines.iter().skip(idx + 1).take(3).any(|next| {
                    let clean = next.split('#').next().unwrap_or("").trim();
                    clean == "persist-credentials: false"
                });
                if !has_persist_false {
                    return Err(format!(
                        "{path}:{} actions/checkout must set `persist-credentials: false` within the next 3 lines",
                        idx + 1
                    ));
                }
            }

            if checkout_count < 1 {
                return Err(format!(
                    "{path} must contain at least one actions/checkout step"
                ));
            }
            if !contains_uncommented(content, "pnpm audit --audit-level=high") {
                return Err(format!("{path} must run `pnpm audit --audit-level=high`"));
            }
            if !contains_uncommented(content, "cargo audit --file src-tauri/Cargo.lock") {
                return Err(format!(
                    "{path} must run `cargo audit --file src-tauri/Cargo.lock`"
                ));
            }
            let has_sha_pinned_install_action = content.lines().any(|line| {
                let code = line.split('#').next().unwrap_or("");
                let Some((_, after)) = code.split_once("taiki-e/install-action@") else {
                    return false;
                };
                let token = after.split_whitespace().next().unwrap_or("");
                token.len() == 40
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
            if !has_sha_pinned_install_action {
                return Err(format!(
                    "{path} must install cargo-audit via SHA-pinned taiki-e/install-action"
                ));
            }
        }

        if !contains_uncommented(release_yml, "SHA256SUMS.txt") {
            return Err(".github/workflows/release.yml must generate SHA256SUMS.txt".to_string());
        }
        if !contains_uncommented(release_yml, "gh release upload") {
            return Err(
                ".github/workflows/release.yml must upload SHA256SUMS.txt via `gh release upload`"
                    .to_string(),
            );
        }

        let mut in_run_block: Option<usize> = None;
        for (line_idx, raw_line) in release_yml.lines().enumerate() {
            let trimmed = raw_line.trim();
            let indent = raw_line.len() - raw_line.trim_start().len();

            if let Some(run_col) = in_run_block {
                if trimmed.is_empty() {
                    continue;
                }
                if indent > run_col {
                    if raw_line.contains("inputs.tag") || raw_line.contains("github.ref_name") {
                        return Err(format!(
                            ".github/workflows/release.yml:{} must not interpolate inputs.tag or github.ref_name inside a `run:` script body",
                            line_idx + 1
                        ));
                    }
                    continue;
                }
                in_run_block = None;
            }

            if trimmed.starts_with('#') {
                continue;
            }

            let Some((run_col, rest)) = strip_yaml_key(trimmed, indent, "run:") else {
                continue;
            };

            let after_run = rest.trim();
            if !(after_run.is_empty() || after_run.starts_with('|') || after_run.starts_with('>'))
                && (after_run.contains("inputs.tag") || after_run.contains("github.ref_name"))
            {
                return Err(format!(
                    ".github/workflows/release.yml:{} must not interpolate inputs.tag or github.ref_name in a `run:` line",
                    line_idx + 1
                ));
            }
            in_run_block = Some(run_col);
        }

        Ok(())
    }

    #[test]
    fn github_workflows_harden_checkout_audits_and_release_checksums() {
        let ci_yml = include_str!("../../../.github/workflows/ci.yml");
        let release_yml = include_str!("../../../.github/workflows/release.yml");

        let workflows = [
            (".github/workflows/ci.yml", ci_yml),
            (".github/workflows/release.yml", release_yml),
        ];

        validate_workflow_hardening(&workflows, release_yml)
            .expect("workflow security hardening checks must pass");
    }

    #[test]
    fn workflow_hardening_validator_rejects_comment_and_run_scalar_bypasses() {
        let valid_release = "\
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262
        with:
          persist-credentials: false
      - run: pnpm audit --audit-level=high
      - uses: taiki-e/install-action@43dc658ea8a4fa76c68a84c0acd17c34169b6e2a
      - run: cargo audit --file src-tauri/Cargo.lock
      - name: Checksums
        env:
          RELEASE_TAG: ${{ inputs.tag }}
        run: |
          echo SHA256SUMS.txt
          gh release upload \"$env:RELEASE_TAG\" SHA256SUMS.txt --clobber
";
        assert!(validate_workflow_hardening(&[("rel", valid_release)], valid_release).is_ok());

        // Bypass 1: commented-out audit/upload lines must be rejected.
        let commented_audit = valid_release.replace(
            "- run: pnpm audit --audit-level=high",
            "# - run: pnpm audit --audit-level=high",
        );
        assert!(
            validate_workflow_hardening(&[("rel", &commented_audit)], &commented_audit).is_err()
        );

        let commented_upload = valid_release.replace("gh release upload", "# gh release upload");
        assert!(
            validate_workflow_hardening(&[("rel", &commented_upload)], &commented_upload).is_err()
        );

        // Bypass 2: `-   run:` with multiple spaces after `-` must still be parsed as `run:`.
        let multi_space_dash_run =
            format!("{valid_release}      -   run: echo ${{{{ github.ref_name }}}}\n");
        assert!(
            validate_workflow_hardening(&[("rel", &multi_space_dash_run)], &multi_space_dash_run)
                .is_err()
        );

        let multi_space_block_run =
            format!("{valid_release}      -   run: |\n            echo ${{{{ inputs.tag }}}}\n");
        assert!(
            validate_workflow_hardening(&[("rel", &multi_space_block_run)], &multi_space_block_run)
                .is_err()
        );

        // Bypass 3: multi-line plain scalar `run:` continuations must be scanned.
        let multiline_plain_run = format!(
            "{valid_release}      - name: Multi\n        run: echo safe &&\n          echo ${{{{ inputs.tag }}}}\n"
        );
        assert!(
            validate_workflow_hardening(&[("rel", &multiline_plain_run)], &multiline_plain_run)
                .is_err()
        );

        // Ensure sibling `env:` after inline `run:` is not misclassified as a continuation.
        let inline_run_then_env = format!(
            "{valid_release}      - name: InlineThenEnv\n        run: echo safe\n        env:\n          TAG: ${{{{ inputs.tag }}}}\n"
        );
        assert!(
            validate_workflow_hardening(&[("rel", &inline_run_then_env)], &inline_run_then_env)
                .is_ok()
        );
    }
}
