//! Local link checker: every relative `href`/`src` in the output must point to
//! a file. Reports only; never fails the build.

use std::path::Path;

#[derive(Default)]
pub struct Report {
    pub files: usize,
    pub links: usize,
    pub broken: Vec<String>,
}

/// Values of `attr="..."` in `html`.
fn values<'a>(html: &'a str, attr: &str) -> Vec<&'a str> {
    let needle = format!("{attr}=\"");
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = html[from..].find(&needle) {
        let start = from + offset + needle.len();
        let Some(len) = html[start..].find('"') else {
            break;
        };
        // Only whole attribute names (preceded by whitespace).
        let before = html[..from + offset].chars().last();
        if before.is_none_or(char::is_whitespace) {
            found.push(&html[start..start + len]);
        }
        from = start + len;
    }
    found
}

fn is_local(link: &str) -> bool {
    !(link.is_empty()
        || link.starts_with('#')
        || link.starts_with("http:")
        || link.starts_with("https:")
        || link.starts_with("mailto:")
        || link.starts_with("javascript:")
        || link.starts_with("data:")
        || link.starts_with("//"))
}

pub fn check(out: &Path) -> Report {
    let mut report = Report::default();
    let mut stack = vec![out.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name == "static.files") {
                    continue;
                }
                stack.push(path);
            } else if path.extension().is_some_and(|extension| extension == "html") {
                let Ok(html) = std::fs::read_to_string(&path) else {
                    continue;
                };
                report.files += 1;
                for link in values(&html, "href").into_iter().chain(values(&html, "src")) {
                    if !is_local(link) {
                        continue;
                    }
                    report.links += 1;
                    let file = link.split(['#', '?']).next().unwrap_or("");
                    if file.is_empty() {
                        continue;
                    }
                    let target = path.parent().unwrap().join(file);
                    if !target.exists() && report.broken.len() < 10_000 {
                        report.broken.push(format!(
                            "{} -> {}",
                            path.strip_prefix(out).unwrap_or(&path).display(),
                            link
                        ));
                    }
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_attribute_values() {
        let html = r#"<a href="x.html">a</a> <img src="i.png"> <div data-href="no">"#;
        assert_eq!(values(html, "href"), ["x.html"]);
        assert_eq!(values(html, "src"), ["i.png"]);
    }

    #[test]
    fn local_detection() {
        assert!(is_local("../a.html"));
        assert!(!is_local("https://x"));
        assert!(!is_local("#frag"));
    }
}
