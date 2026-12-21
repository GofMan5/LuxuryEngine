//! Tiny M1 presentation asset, not the future scene/project format.
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const MAX_BYTES: u64 = 256;

/// Reads four linear RGBA channels in [0,1] after a version marker.
/// No working-directory fallback: the package must be complete.
pub fn load(executable: &Path) -> io::Result<[f64; 4]> {
    let root = executable
        .parent()
        .ok_or_else(|| io::Error::other("Executable has no parent directory"))?;
    let path = root.join("assets/clear-color.txt");
    let file = File::open(&path).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Cannot open presentation asset {}: {e}", path.display()),
        )
    })?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Presentation asset must be a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    parse(&bytes).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Invalid presentation asset {}: {e}", path.display()),
        )
    })
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn parse(bytes: &[u8]) -> io::Result<[f64; 4]> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("Asset exceeds 256 bytes"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("Asset must be UTF-8"))?;
    let mut words = text.split_whitespace();
    if words.next() != Some("luxury-clear-v1") {
        return Err(invalid("Unsupported presentation asset version"));
    }
    let mut channels = [0.0; 4];
    for channel in &mut channels {
        *channel = words
            .next()
            .ok_or_else(|| invalid("Expected four RGBA channels"))?
            .parse()
            .map_err(|_| invalid("Channel must be a number"))?;
        if !f64::is_finite(*channel) || !(0.0..=1.0).contains(channel) {
            return Err(invalid("Channel must be finite and in [0,1]"));
        }
    }
    if words.next().is_some() {
        return Err(invalid("Unexpected trailing fields"));
    }
    Ok(channels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_versioned_color_rejects_malformed_data() {
        assert_eq!(
            parse(b"luxury-clear-v1\n0 0.5 1 1\n").unwrap(),
            [0.0, 0.5, 1.0, 1.0]
        );
        for value in [
            "",
            "luxury-clear-v2 0 0 0 1",
            "luxury-clear-v1 0 0 1",
            "luxury-clear-v1 0 0 0 1 extra",
            "luxury-clear-v1 NaN 0 0 1",
            "luxury-clear-v1 inf 0 0 1",
            "luxury-clear-v1 -1 0 0 1",
            "luxury-clear-v1 2 0 0 1",
        ] {
            assert!(parse(value.as_bytes()).is_err(), "{value}");
        }
        assert!(parse(&[b' '; 257]).is_err());
        assert!(parse(&[255]).is_err());
    }
}
