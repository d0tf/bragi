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
                5usize,
            ),
            (
                ".github/workflows/release.yml",
                include_str!("../../../.github/workflows/release.yml"),
                6usize,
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
}
