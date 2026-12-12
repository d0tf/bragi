use crate::models::DeepLinkTarget;
use crate::platform;
use crate::state::SharedAppState;
use crate::ytm;
use tauri::Emitter;
#[cfg(desktop)]
use tauri_plugin_deep_link::DeepLinkExt;

const MAX_DEEP_LINK_LEN: usize = 2048;
const MAX_DEEP_LINK_QUERY_PAIRS: usize = 64;

/// Parse and strictly validate a `bragi://play?...` deep-link URI matching `landing-page/js/listen.js`.
/// Accepted query keys (priority order, first present key decides): `v`, `list`, `browse`, `channel`.
/// Rejects any other scheme, host, or invalid YouTube ID and ignores all extra tracking parameters.
pub fn parse_bragi_deep_link(raw: &str) -> Option<DeepLinkTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_DEEP_LINK_LEN {
        return None;
    }

    let parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("bragi") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return None;
    }

    let host_ok = parsed
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("play"))
        && (parsed.path().is_empty() || parsed.path() == "/");
    let path_ok =
        parsed.host_str().is_none() && parsed.path().trim_matches('/').eq_ignore_ascii_case("play");
    if !host_ok && !path_ok {
        return None;
    }

    let mut v_slot: Option<String> = None;
    let mut list_slot: Option<String> = None;
    let mut browse_slot: Option<String> = None;
    let mut channel_slot: Option<String> = None;

    for (k, v) in parsed.query_pairs().take(MAX_DEEP_LINK_QUERY_PAIRS) {
        match k.as_ref() {
            "v" if v_slot.is_none() => v_slot = Some(v.into_owned()),
            "list" if list_slot.is_none() => list_slot = Some(v.into_owned()),
            "browse" if browse_slot.is_none() => browse_slot = Some(v.into_owned()),
            "channel" if channel_slot.is_none() => channel_slot = Some(v.into_owned()),
            _ => {}
        }
    }

    for (key, raw_val) in [
        ("v", v_slot),
        ("list", list_slot),
        ("browse", browse_slot),
        ("channel", channel_slot),
    ] {
        let Some(raw_val) = raw_val else {
            continue;
        };
        let id = raw_val.trim();
        if !ytm::is_valid_youtube_id(id) {
            return None;
        }
        return match key {
            "v" => Some(DeepLinkTarget {
                kind: "track".into(),
                id: id.to_string(),
            }),
            "list" => {
                if id.starts_with("OLAK5uy_") {
                    Some(DeepLinkTarget {
                        kind: "album".into(),
                        id: id.to_string(),
                    })
                } else {
                    let clean_id = id
                        .strip_prefix("VL")
                        .filter(|rest| !rest.is_empty())
                        .unwrap_or(id);
                    Some(DeepLinkTarget {
                        kind: "playlist".into(),
                        id: clean_id.to_string(),
                    })
                }
            }
            "browse" => Some(DeepLinkTarget {
                kind: "album".into(),
                id: id.to_string(),
            }),
            "channel" => Some(DeepLinkTarget {
                kind: "artist".into(),
                id: id.to_string(),
            }),
            _ => None,
        };
    }

    None
}

pub(crate) fn dispatch_deep_link_target(app: &tauri::AppHandle, target: DeepLinkTarget) {
    use tauri::Manager;

    if let Some(state) = app.try_state::<SharedAppState>() {
        *state.pending_deep_link.lock() = Some(target);
    }
    platform::windows::show_or_recreate_main_window(app);
    let _ = app.emit("bragi:deep-link", ());
}

/// Register `bragi://` deep-link scheme & wire cold-start + running-instance handling.
pub(crate) fn init_deep_links(app: &tauri::App, state: &SharedAppState) {
    #[cfg(desktop)]
    {
        if let Err(err) = app.deep_link().register_all() {
            tracing::warn!("Could not register bragi:// deep-link scheme at runtime: {err}");
        }

        let initial_target = app
            .deep_link()
            .get_current()
            .ok()
            .flatten()
            .and_then(|urls| {
                urls.into_iter()
                    .find_map(|u| parse_bragi_deep_link(u.as_str()))
            })
            .or_else(|| {
                std::env::args()
                    .skip(1)
                    .find_map(|arg| parse_bragi_deep_link(&arg))
            });
        if let Some(target) = initial_target {
            *state.pending_deep_link.lock() = Some(target);
        }

        let app_deep_link = app.handle().clone();
        app.deep_link().on_open_url(move |event| {
            if let Some(target) = event
                .urls()
                .into_iter()
                .find_map(|u| parse_bragi_deep_link(u.as_str()))
            {
                dispatch_deep_link_target(&app_deep_link, target);
            }
        });
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bragi_deep_link_validates_all_listen_targets_and_rejects_malformed_uris() {
        assert_eq!(
            parse_bragi_deep_link("bragi://play?v=HBuKgYt4aeM&si=tracker&utm_source=x"),
            Some(DeepLinkTarget {
                kind: "track".into(),
                id: "HBuKgYt4aeM".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?list=VLPLabc123_XYZ"),
            Some(DeepLinkTarget {
                kind: "playlist".into(),
                id: "PLabc123_XYZ".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?list=OLAK5uy_n8cQcZ6OIsB"),
            Some(DeepLinkTarget {
                kind: "album".into(),
                id: "OLAK5uy_n8cQcZ6OIsB".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?browse=MPREb_n8cQcZ6OIsB"),
            Some(DeepLinkTarget {
                kind: "album".into(),
                id: "MPREb_n8cQcZ6OIsB".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi://play?channel=UCC_OGcKdYY-aWFvVMFVGbzw"),
            Some(DeepLinkTarget {
                kind: "artist".into(),
                id: "UCC_OGcKdYY-aWFvVMFVGbzw".into(),
            })
        );

        // Priority key present with invalid ID must fail rather than falling through
        assert_eq!(
            parse_bragi_deep_link("bragi://play?v=../evil&list=PLabc123"),
            None
        );

        // Disallowed schemes, hosts, and empty/malformed IDs
        let rejected = [
            "https://bragi.teamtom.club/listen?v=HBuKgYt4aeM",
            "javascript:alert(1)",
            "bragi://settings?v=HBuKgYt4aeM",
            "bragi://play",
            "bragi://play?v=",
            "bragi://play?v=bad/id",
            "bragi://play?unknown=HBuKgYt4aeM",
            "bragi://user:pass@play?v=HBuKgYt4aeM",
            "bragi://play:8080?v=HBuKgYt4aeM",
            "bragi://play/extra?v=HBuKgYt4aeM",
        ];
        for raw in rejected {
            assert_eq!(
                parse_bragi_deep_link(raw),
                None,
                "expected deep link to be rejected: {raw}"
            );
        }

        // Valid trailing slash and hostless variants
        assert_eq!(
            parse_bragi_deep_link("bragi://play/?v=HBuKgYt4aeM"),
            Some(DeepLinkTarget {
                kind: "track".into(),
                id: "HBuKgYt4aeM".into(),
            })
        );
        assert_eq!(
            parse_bragi_deep_link("bragi:play?v=HBuKgYt4aeM"),
            Some(DeepLinkTarget {
                kind: "track".into(),
                id: "HBuKgYt4aeM".into(),
            })
        );

        // Rejects URIs exceeding MAX_DEEP_LINK_LEN (2048 bytes)
        let padding = "a".repeat(2040);
        let too_long = format!("bragi://play?v=HBuKgYt4aeM&pad={padding}");
        assert!(too_long.len() > MAX_DEEP_LINK_LEN);
        assert_eq!(parse_bragi_deep_link(&too_long), None);

        // Ignores query keys beyond MAX_DEEP_LINK_QUERY_PAIRS (64)
        let mut many_pairs = String::from("bragi://play?");
        for i in 0..64 {
            if i > 0 {
                many_pairs.push('&');
            }
            many_pairs.push_str(&format!("k{i}=1"));
        }
        many_pairs.push_str("&v=HBuKgYt4aeM");
        assert_eq!(parse_bragi_deep_link(&many_pairs), None);
    }
}
