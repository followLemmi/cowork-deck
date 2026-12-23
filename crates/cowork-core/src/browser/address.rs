//! What a person types where the address goes.

/// The schemes a tab opens. The browser's own pages are not among them: they change
/// what the deck relies on.
const OPENS: [&str; 4] = ["http", "https", "file", "about"];

/// The address that `typed` means: one that is written out, a host, or words to look for.
pub fn read(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("There is no address.".into());
    }
    if let Some((scheme, rest)) = typed.split_once(':') {
        let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        // `localhost:3000` begins like a scheme and is a host with its port.
        let port = rest.split(['/', '?', '#']).next().is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        if is_scheme && !port && !typed.contains(' ') {
            let scheme = scheme.to_ascii_lowercase();
            return if !OPENS.contains(&scheme.as_str()) || (scheme == "about" && rest != "blank") {
                Err(format!("A tab does not open {scheme}: addresses."))
            } else {
                Ok(format!("{scheme}:{rest}"))
            };
        }
    }
    let host = typed.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.rsplit_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    let near = name == "localhost" || name.ends_with(".localhost") || name.starts_with('[') || name.parse::<std::net::Ipv4Addr>().is_ok();
    let is_host = near || port.is_some() || (name.contains('.') && !name.starts_with('.') && !name.ends_with('.'));
    if is_host && !typed.contains(' ') {
        // What is served on a port of its own, or near, seldom has a certificate.
        return Ok(format!("{}://{typed}", if near || port.is_some_and(|p| p != "443") { "http" } else { "https" }));
    }
    let words: String = typed.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    Ok(format!("https://duckduckgo.com/?q={words}"))
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn an_address_a_host_and_words_are_told_apart() {
        for (typed, means) in [
            ("https://acme.dev/a?b#c", "https://acme.dev/a?b#c"), ("HTTP://acme.dev", "http://acme.dev"), (" localhost:3000/x ", "http://localhost:3000/x"),
            ("localhost", "http://localhost"), ("app.localhost:80", "http://app.localhost:80"), ("127.0.0.1:8080", "http://127.0.0.1:8080"), ("[::1]:3000", "http://[::1]:3000"),
            ("acme.dev/docs", "https://acme.dev/docs"), ("build:8080", "http://build:8080"), ("acme.dev:443", "https://acme.dev:443"), ("file:///tmp/report.html", "file:///tmp/report.html"),
            ("about:blank", "about:blank"), ("пример.рф", "https://пример.рф"),
            ("how to: rust", "https://duckduckgo.com/?q=how%20to%3A%20rust"), ("борщ", "https://duckduckgo.com/?q=%D0%B1%D0%BE%D1%80%D1%89"), ("...", "https://duckduckgo.com/?q=%2E%2E%2E"),
        ] {
            assert_eq!(read(typed).as_deref(), Ok(means), "{typed}");
        }
        for typed in ["", "  ", "chrome://settings", "javascript:alert(1)", "data:text/html,x", "about:gpu", "view-source:https://a.b"] {
            assert!(read(typed).is_err(), "{typed}");
        }
    }
}
