//! The password file, read as libpq reads it (PostgreSQL's documentation, "The Password File"):
//! `PGPASSFILE`, else `~/.pgpass` (`%APPDATA%\postgresql\pgpass.conf` on Windows). Each line is
//! `hostname:port:database:username:password`; any of the first four may be `*`; `\` escapes `:`
//! and `\`; lines starting with `#` are comments; the first line that matches gives the password.
//! On Unix the file is ignored when its group or others may read it, as libpq does.
//!
//! It is read only when neither the connection string nor `PGPASSWORD` gives a password, and the
//! password goes straight to the driver: it is never returned in an error or a log.

use std::io::Read;
use std::path::{Path, PathBuf};

/// The most of the file read: a password file is a few lines, a larger one is not one.
const MAX_BYTES: u64 = 1 << 20;

/// What the connection is to, as the file's first four fields compare it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target<'a> {
    pub(crate) host: &'a str,
    pub(crate) port: u16,
    pub(crate) database: &'a str,
    pub(crate) user: &'a str,
}

/// What looking in the password file gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    Found(String),
    /// No file, or no line for this connection.
    None,
    /// The file is there but was not read; why, to add to a failed connection's error.
    Ignored(String),
}

/// Where libpq looks for the file: `PGPASSFILE`, else the home folder's.
pub(crate) fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PGPASSFILE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("postgresql").join("pgpass.conf"))
    } else {
        std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".pgpass"))
    }
}

/// The password the file at `path` gives for `target`.
pub(crate) fn lookup(path: &Path, target: &Target<'_>) -> Lookup {
    let Ok(meta) = std::fs::metadata(path) else { return Lookup::None };
    if !meta.is_file() {
        return Lookup::Ignored(format!("the password file {} is not a plain file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Lookup::Ignored(format!("the password file {} was not read: others may read it (chmod 0600 it, as libpq asks)", path.display()));
        }
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES).read_to_end(&mut bytes));
    if read.is_err() {
        return Lookup::Ignored(format!("the password file {} can't be read", path.display()));
    }
    match find(&String::from_utf8_lossy(&bytes), target) {
        Some(p) => Lookup::Found(p),
        None => Lookup::None,
    }
}

/// The password of the first line of `text` that matches `target`.
pub(crate) fn find(text: &str, target: &Target<'_>) -> Option<String> {
    let port = target.port.to_string();
    let wanted = [target.host, port.as_str(), target.database, target.user];
    text.lines().filter(|l| !l.starts_with('#')).find_map(|line| {
        let fields = fields(line.trim_end_matches('\r'));
        let (keys, password) = (fields.get(..4)?, fields.get(4)?);
        let matches = keys.iter().zip(wanted).all(|((value, star), want)| *star || value == want);
        matches.then(|| password.0.clone())
    })
}

/// A line's fields, unescaped, each with whether it is a bare `*` (an escaped `\*` is a star).
fn fields(line: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let (mut field, mut escaped_any) = (String::new(), false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                // A trailing `\` stands for itself.
                field.push(chars.next().unwrap_or('\\'));
                escaped_any = true;
            }
            ':' => {
                let star = field == "*" && !escaped_any;
                out.push((std::mem::take(&mut field), star));
                escaped_any = false;
            }
            c => field.push(c),
        }
    }
    let star = field == "*" && !escaped_any;
    out.push((field, star));
    out
}

/// The host as the file names it: `localhost` for a Unix socket (a path) or no host, as libpq.
pub(crate) fn host_name(host: Option<&str>) -> &str {
    match host {
        Some(h) if !h.is_empty() && !h.starts_with('/') => h,
        _ => "localhost",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target<'a>(host: &'a str, port: u16, database: &'a str, user: &'a str) -> Target<'a> {
        Target { host, port, database, user }
    }

    #[test]
    fn the_first_matching_line_gives_the_password() {
        let text = "# comment:*:*:*:nope\n\
                    db.example:5432:sales:alice:first\n\
                    *:5432:*:alice:second\n\
                    *:*:*:*:any\n";
        assert_eq!(find(text, &target("db.example", 5432, "sales", "alice")).as_deref(), Some("first"));
        assert_eq!(find(text, &target("other", 5432, "hr", "alice")).as_deref(), Some("second"));
        assert_eq!(find(text, &target("other", 5433, "hr", "alice")).as_deref(), Some("any"));
        assert_eq!(find("db:5432:sales:alice:x\n", &target("db", 5432, "sales", "bob")), None);
        // Short lines and blank lines are skipped, Windows line ends are fine.
        assert_eq!(find("\nshort:line\r\ndb:5432:s:u:pw\r\n", &target("db", 5432, "s", "u")).as_deref(), Some("pw"));
    }

    #[test]
    fn escapes_keep_colons_and_backslashes_and_an_escaped_star_is_a_star() {
        // A password with `:` and `\`, a user with `:`.
        let text = r"db:5432:s:us\:er:p\:a\\ss:ignored";
        assert_eq!(find(text, &target("db", 5432, "s", "us:er")).as_deref(), Some(r"p:a\ss"));
        let text = r"db:5432:s:\*:pw";
        assert_eq!(find(text, &target("db", 5432, "s", "anyone")), None);
        assert_eq!(find(text, &target("db", 5432, "s", "*")).as_deref(), Some("pw"));
        // A field that only starts with `*` is not a wildcard.
        assert_eq!(find("*db:5432:s:u:pw", &target("xdb", 5432, "s", "u")), None);
    }

    #[test]
    fn sockets_and_no_host_are_localhost() {
        assert_eq!(host_name(None), "localhost");
        assert_eq!(host_name(Some("/var/run/postgresql")), "localhost");
        assert_eq!(host_name(Some("")), "localhost");
        assert_eq!(host_name(Some("db.example")), "db.example");
    }

    #[test]
    fn the_file_is_read_only_when_others_cannot_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pgpass");
        let t = target("db", 5432, "s", "u");
        assert_eq!(lookup(&file, &t), Lookup::None, "no file");
        std::fs::write(&file, "db:5432:s:u:secret\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            let Lookup::Ignored(why) = lookup(&file, &t) else { panic!("a file others may read is ignored") };
            assert!(why.contains("chmod 0600") && !why.contains("secret"), "{why}");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(lookup(&file, &t), Lookup::Found("secret".into()));
        assert_eq!(lookup(&file, &target("db", 5432, "s", "v")), Lookup::None);
        assert!(matches!(lookup(dir.path(), &t), Lookup::Ignored(_)), "a folder is not a password file");
    }
}
