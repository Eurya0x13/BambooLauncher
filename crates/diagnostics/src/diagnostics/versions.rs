//! Only decide constraints we understand. Loader-specific qualifiers and compound
//! ranges outside this subset must not turn into false incompatibilities.
use std::cmp::Ordering;

fn numeric(version: &str) -> Option<Vec<u64>> {
    let version = version.split('+').next()?.split('-').next()?;
    let mut parts = Vec::new();

    for part in version.split('.') {
        if parts.len() == 8 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }

        parts.push(part.parse().ok()?);
    }

    Some(parts)
}

fn compare(a: &str, b: &str) -> Option<Ordering> {
    if a == b {
        return Some(Ordering::Equal);
    }

    let mut left = numeric(a)?;
    let mut right = numeric(b)?;
    let n = left.len().max(right.len());

    left.resize(n, 0);
    right.resize(n, 0);
    let order = left.cmp(&right);
    if !order.is_eq() {
        return Some(order);
    }

    // Fabric uses a trailing '-' as the lower bound before all prereleases.
    fn suffix(s: &str) -> Option<&str> {
        s.split('+').next()?.split_once('-').map(|(_, v)| v)
    }

    Some(match (suffix(a), suffix(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) if a == b || a.is_empty() || b.is_empty() => a.cmp(b),
        (Some(a), Some(b)) => semver::Prerelease::new(a)
            .ok()?
            .cmp(&semver::Prerelease::new(b).ok()?),
    })
}

fn predicate(version: &str, term: &str) -> Option<bool> {
    for op in [">=", "<=", ">", "<", "=", "~", "^", ""] {
        let Some(target) = term.strip_prefix(op) else {
            continue;
        };

        if matches!(op, "" | "=") && matches!(target.rsplit('.').next(), Some("x" | "X" | "*")) {
            if target.len() == 1 {
                return Some(true);
            }

            let prefix = numeric(&target[..target.len() - 2])?;
            return Some(numeric(version)?.starts_with(&prefix));
        }

        let cmp = compare(version, target)?;
        return Some(match op {
            ">=" => cmp.is_ge(),
            "<=" => cmp.is_le(),
            ">" => cmp.is_gt(),
            "<" => cmp.is_lt(),
            "~" | "^" => {
                let a = numeric(version)?;
                let b = numeric(target)?;

                cmp.is_ge()
                    && a[0] == b[0]
                    && (op == "^" || a.get(1).unwrap_or(&0) == b.get(1).unwrap_or(&0))
            }
            _ => cmp.is_eq(),
        });
    }

    None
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
