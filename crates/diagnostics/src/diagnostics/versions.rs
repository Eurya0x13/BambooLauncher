//! Only decide constraints we understand. Loader-specific qualifiers and compound
//! ranges outside this subset must not turn into false incompatibilities.
use std::cmp::Ordering;

struct Numeric<'a> {
    parts: [u64; 8],
    len: usize,
    suffix: Option<&'a str>,
}

impl<'a> Numeric<'a> {
    fn parse(version: &'a str) -> Option<Self> {
        let version = version.split('+').next()?;
        let (core, suffix) = version
            .split_once('-')
            .map_or((version, None), |(core, suffix)| (core, Some(suffix)));
        let mut parts = [0; 8];
        let mut len = 0;

        for part in core.split('.') {
            *parts.get_mut(len)? = part.parse().ok()?;
            len += 1;
        }

        Some(Self { parts, len, suffix })
    }

    fn compare(&self, other: &Self) -> Option<Ordering> {
        let order = self.parts.cmp(&other.parts);
        if !order.is_eq() {
            return Some(order);
        }

        // Fabric uses a trailing '-' as the lower bound before all prereleases.
        Some(match (self.suffix, other.suffix) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) if a == b || a.is_empty() || b.is_empty() => a.cmp(b),
            (Some(a), Some(b)) => semver::Prerelease::new(a)
                .ok()?
                .cmp(&semver::Prerelease::new(b).ok()?),
        })
    }
}

fn compare(a: &str, b: &str) -> Option<Ordering> {
    if a == b {
        return Some(Ordering::Equal);
    }

    Numeric::parse(a)?.compare(&Numeric::parse(b)?)
}

fn predicate(version: &str, term: &str) -> Option<bool> {
    let (op, target) = [">=", "<=", ">", "<", "=", "~", "^"]
        .into_iter()
        .find_map(|op| term.strip_prefix(op).map(|target| (op, target)))
        .unwrap_or(("", term));

    if matches!(op, "" | "=") && matches!(target.rsplit('.').next(), Some("x" | "X" | "*")) {
        if target.len() == 1 {
            return Some(true);
        }

        // Wildcards compare explicitly supplied components, without zero padding.
        let prefix = Numeric::parse(&target[..target.len() - 2])?;
        let actual = Numeric::parse(version)?;
        return Some(actual.parts[..actual.len].starts_with(&prefix.parts[..prefix.len]));
    }

    if matches!(op, "~" | "^") {
        let a = Numeric::parse(version)?;
        let b = Numeric::parse(target)?;
        let prefix_len = if op == "^" { 1 } else { 2 };
        return Some(a.compare(&b)?.is_ge() && a.parts[..prefix_len] == b.parts[..prefix_len]);
    }

    let cmp = compare(version, target)?;
    Some(match op {
        ">=" => cmp.is_ge(),
        "<=" => cmp.is_le(),
        ">" => cmp.is_gt(),
        "<" => cmp.is_lt(),
        _ => cmp.is_eq(),
    })
}

pub(super) fn matches(version: &str, req: &str) -> Option<bool> {
    let req = req.trim();
    if req.is_empty() || req == "*" {
        return Some(true);
    }

    if version.is_empty() || version.contains('$') {
        return None;
    }

    if req.starts_with(['[', '(']) && req.ends_with([']', ')']) {
        let body = &req[1..req.len() - 1];
        if let Some((lo, hi)) = body.split_once(',') {
            let lower = lo.trim().is_empty()
                || match compare(version, lo.trim())? {
                    Ordering::Greater => true,
                    Ordering::Less => false,
                    Ordering::Equal => req.starts_with('['),
                };
            let upper = hi.trim().is_empty()
                || match compare(version, hi.trim())? {
                    Ordering::Greater => false,
                    Ordering::Less => true,
                    Ordering::Equal => req.ends_with(']'),
                };
            return Some(lower && upper);
        }

        return compare(version, body.trim()).map(Ordering::is_eq);
    }

    req.split_whitespace()
        .try_fold(true, |ok, term| Some(predicate(version, term)? && ok))
}

// Alternatives are disjunctive. An unknown alternative may still satisfy a dependency.
pub(super) fn any(values: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut result = Some(false);
    for value in values {
        match value {
            Some(true) => return Some(true),
            None => result = None,
            Some(false) => {}
        }
    }

    result
}
