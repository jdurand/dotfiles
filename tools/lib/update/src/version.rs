use std::cmp::Ordering;
use std::fmt;

/// `major.minor.patch` with an optional pre-release (`1.2.3-rc.1`).
/// A final release sorts above its own pre-releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: String,
}

impl Version {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        let (num, pre) = match s.split_once('-') {
            Some((n, p))
                if !p.is_empty()
                    && p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') =>
            {
                (n, p.to_string())
            }
            None => (s, String::new()),
            Some(_) => return None,
        };
        let mut parts = num.split('.');
        let major = parse_num(parts.next()?)?;
        let minor = parse_num(parts.next()?)?;
        let patch = parse_num(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn pre(&self) -> &str {
        &self.pre
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// Accept `1.2.3` or `{tag_prefix}1.2.3`.
    pub fn parse_request(raw: &str, tag_prefix: &str) -> Option<Self> {
        let s = raw.trim();
        Self::parse(s.strip_prefix(tag_prefix).unwrap_or(s))
    }

    pub fn from_tag(tag: &str, tag_prefix: &str) -> Option<Self> {
        Self::parse(tag.strip_prefix(tag_prefix)?)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| cmp_pre(&self.pre, &other.pre))
    }
}

fn parse_num(s: &str) -> Option<u64> {
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

fn cmp_pre(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            let left: Vec<&str> = a.split('.').collect();
            let right: Vec<&str> = b.split('.').collect();
            for (x, y) in left.iter().zip(&right) {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => (*x).cmp(*y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            left.len().cmp(&right.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders_semver() {
        let a = Version::parse("1.2.3").unwrap();
        let b = Version::parse("1.2.4").unwrap();
        let pre = Version::parse("1.2.3-rc.1").unwrap();
        let pre2 = Version::parse("1.2.3-rc.2").unwrap();
        assert!(a < b);
        assert!(pre < a);
        assert!(pre < pre2);
        assert_eq!(a.to_string(), "1.2.3");
        assert_eq!(pre.to_string(), "1.2.3-rc.1");
    }

    #[test]
    fn rejects_leading_zeros_and_short_forms() {
        assert!(Version::parse("01.2.3").is_none());
        assert!(Version::parse("1.2").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("v1.2.3").is_none());
        assert!(Version::parse("1.2.3-").is_none());
    }

    #[test]
    fn parse_request_strips_tag_prefix() {
        let v = Version::parse_request("mux-v0.1.0", "mux-v").unwrap();
        assert_eq!(v.to_string(), "0.1.0");
        assert!(Version::from_tag("other-v0.1.0", "mux-v").is_none());
        assert_eq!(
            Version::from_tag("mux-v1.0.0-rc.1", "mux-v")
                .unwrap()
                .to_string(),
            "1.0.0-rc.1"
        );
    }
}
