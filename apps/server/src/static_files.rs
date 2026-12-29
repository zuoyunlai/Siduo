use std::fs;
use std::path::{Path, PathBuf};

pub struct StaticFiles {
    root: PathBuf,
}

pub struct ServedFile {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl StaticFiles {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn get(&self, url_path: &str) -> ServedFile {
        let Some(decoded) = percent_decode(url_path) else {
            return ServedFile {
                status: 400,
                content_type: "text/plain; charset=utf-8",
                body: b"bad path".to_vec(),
            };
        };
        if decoded.contains('\0') || decoded.contains('\\') {
            return forbidden();
        }
        let mut relative = PathBuf::new();
        for segment in decoded.split('/') {
            if segment.is_empty() || segment == "." {
                continue;
            }
            if segment == ".." {
                return forbidden();
            }
            relative.push(segment);
        }
        let root = &self.root;
        let mut candidates = Vec::new();
        if relative.as_os_str().is_empty() {
            candidates.push(root.join("index.html"));
        } else {
            candidates.push(root.join(&relative));
        }
        for candidate in candidates {
            if candidate.is_file() {
                return read_file(&candidate);
            }
        }
        // SPA fallback: extension-less paths fall back to index.html.
        let has_extension = Path::new(&decoded).extension().is_some();
        if !has_extension {
            let index = root.join("index.html");
            if index.is_file() {
                return read_file(&index);
            }
        }
        ServedFile {
            status: 404,
            content_type: "text/plain; charset=utf-8",
            body: b"not found".to_vec(),
        }
    }
}

fn read_file(path: &Path) -> ServedFile {
    match fs::read(path) {
        Ok(body) => ServedFile {
            status: 200,
            content_type: mime_for(path),
            body,
        },
        Err(_) => ServedFile {
            status: 404,
            content_type: "text/plain; charset=utf-8",
            body: b"not found".to_vec(),
        },
    }
}

fn forbidden() -> ServedFile {
    ServedFile {
        status: 403,
        content_type: "text/plain; charset=utf-8",
        body: b"forbidden".to_vec(),
    }
}

pub fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("map") => "application/json",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

pub fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                if index + 2 >= bytes.len() {
                    return None;
                }
                let high = hex_value(bytes[index + 1])?;
                let low = hex_value(bytes[index + 2])?;
                out.push((high << 4) | low);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            other => {
                out.push(other);
                index += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dist(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siduo-serve-static-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("index.html"), "<html>siduo</html>").unwrap();
        fs::write(dir.join("assets").join("app.js"), "console.log(1)").unwrap();
        fs::write(dir.join("assets").join("app.css"), "body{}").unwrap();
        dir
    }

    #[test]
    fn serves_index_and_assets_with_mime() {
        let dir = temp_dist("ok");
        let files = StaticFiles::new(dir.clone());
        let index = files.get("/");
        assert_eq!(index.status, 200);
        assert_eq!(index.body, b"<html>siduo</html>");
        assert!(index.content_type.starts_with("text/html"));
        let js = files.get("/assets/app.js");
        assert_eq!(js.status, 200);
        assert!(js.content_type.starts_with("text/javascript"));
        assert_eq!(
            files.get("/assets/app.css").content_type,
            "text/css; charset=utf-8"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_traversal_and_unknown_assets() {
        let dir = temp_dist("traversal");
        let files = StaticFiles::new(dir.clone());
        assert_eq!(files.get("/../secret.txt").status, 403);
        assert_eq!(files.get("/%2e%2e/secret.txt").status, 403);
        assert_eq!(files.get("/assets/..%5csecret").status, 403);
        assert_eq!(files.get("/missing.js").status, 404);
        assert_eq!(files.get("/some/route").status, 200); // SPA fallback
        let _ = fs::remove_dir_all(&dir);
    }
}
