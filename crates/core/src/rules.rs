/// Name of the pf anchor the daemon loads the rendered rules into.
pub const ANCHOR: &str = "exitguard";

const TABLES: &str = "table <eg_v4> persist\ntable <eg_v6> persist\n";

#[derive(Clone, Debug, PartialEq)]
pub enum RuleSet {
    Empty,
    Blocked,
    Allowed { ifname: String },
}

/// `ifname` is interpolated into pf rules, so only `utunN` names are accepted.
fn valid_ifname(s: &str) -> bool {
    s.strip_prefix("utun")
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// Renders the pf rules for the `exitguard` anchor.
///
/// Panics if an `Allowed` ifname is not `utun<digits>`.
pub fn render(rs: &RuleSet) -> String {
    let mut out = String::from(TABLES);
    match rs {
        RuleSet::Empty => {}
        RuleSet::Blocked => out.push_str(
            "block return out quick inet to <eg_v4>\nblock return out quick inet6 to <eg_v6>\n",
        ),
        RuleSet::Allowed { ifname } => {
            assert!(valid_ifname(ifname), "invalid tunnel ifname: {ifname:?}");
            out.push_str(&format!(
                "block return out quick on ! {ifname} inet to <eg_v4>\n\
block return out quick on ! {ifname} inet6 to <eg_v6>\n\
pass out quick on {ifname} inet to <eg_v4> keep state (if-bound)\n\
pass out quick on {ifname} inet6 to <eg_v6> keep state (if-bound)\n"
            ));
        }
    }
    out
}

/// Returns the main pf ruleset with the `exitguard` anchor reference appended.
/// Unchanged if the anchor line is already present.
pub fn main_ruleset(pf_conf: &str) -> String {
    let line = format!("anchor \"{ANCHOR}\"");
    if pf_conf.lines().any(|l| l.trim() == line) {
        return pf_conf.to_string();
    }
    let mut out = pf_conf.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&line);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HDR: &str = "table <eg_v4> persist\ntable <eg_v6> persist\n";

    #[test]
    fn empty() {
        assert_eq!(render(&RuleSet::Empty), HDR);
    }

    #[test]
    fn blocked() {
        assert_eq!(
            render(&RuleSet::Blocked),
            format!("{HDR}block return out quick inet to <eg_v4>\nblock return out quick inet6 to <eg_v6>\n")
        );
    }

    #[test]
    fn allowed() {
        assert_eq!(
            render(&RuleSet::Allowed {
                ifname: "utun5".into()
            }),
            format!(
                "{HDR}\
block return out quick on ! utun5 inet to <eg_v4>\n\
block return out quick on ! utun5 inet6 to <eg_v6>\n\
pass out quick on utun5 inet to <eg_v4> keep state (if-bound)\n\
pass out quick on utun5 inet6 to <eg_v6> keep state (if-bound)\n"
            )
        );
    }

    #[test]
    fn main_ruleset_appends_anchor_once() {
        let m = main_ruleset("scrub-anchor \"com.apple/*\"\nanchor \"com.apple/*\"\n");
        assert!(m.ends_with("anchor \"exitguard\"\n"));
        assert_eq!(main_ruleset(&m), m); // idempotent
    }

    #[test]
    fn rejects_weird_ifname() {
        assert!(std::panic::catch_unwind(|| render(&RuleSet::Allowed {
            ifname: "en0; pass all".into()
        }))
        .is_err());
    }
}
