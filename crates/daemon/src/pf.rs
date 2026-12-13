use std::io::Write;
use std::process::{Command, Stdio};

const PFCTL: &str = "/sbin/pfctl";
use exitguard_core::ANCHOR;

pub trait Pf {
    fn load_main(&mut self, text: &str) -> Result<(), String>;
    fn enable(&mut self) -> Result<String, String>;
    fn release(&mut self, token: &str) -> Result<(), String>;
    fn load_anchor(&mut self, text: &str) -> Result<(), String>;
    fn replace_table(&mut self, table: &str, addrs: &[String]) -> Result<(), String>;
    fn kill_states_to(&mut self, addr: &str) -> Result<(), String>;
    fn anchor_referenced(&mut self) -> Result<bool, String>;
    /// Whether pf is enabled (`pfctl -s info`).
    fn is_enabled(&mut self) -> Result<bool, String>;
    /// Number of rules loaded in our anchor.
    fn anchor_rule_count(&mut self) -> Result<usize, String>;
    /// Number of addresses in one of our tables (0 if it no longer exists).
    fn table_len(&mut self, table: &str) -> Result<usize, String>;
}

/// Real implementation: shells out to `/sbin/pfctl` (requires root).
pub struct PfCtl;

/// Runs pfctl; returns (stdout, stderr) on success.
fn run(args: &[&str], stdin: Option<&str>) -> Result<(String, String), String> {
    let mut child = Command::new(PFCTL)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn pfctl: {e}"))?;
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .ok_or("pfctl stdin unavailable")?
            .write_all(text.as_bytes())
            .map_err(|e| format!("write pfctl stdin: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait pfctl: {e}"))?;
    let so = String::from_utf8_lossy(&out.stdout).into_owned();
    let se = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.success() {
        Ok((so, se))
    } else {
        Err(format!("pfctl {args:?} failed: {}", se.trim()))
    }
}

/// pfctl arguments and stdin for replacing a table; addresses go over stdin
/// (no temp file). An empty list flushes the table.
pub fn table_args(table: &str, addrs: &[String]) -> (Vec<String>, Option<String>) {
    let base = ["-a", ANCHOR, "-t", table, "-T"].map(String::from);
    let mut args = base.to_vec();
    if addrs.is_empty() {
        args.push("flush".into());
        return (args, None);
    }
    args.extend(["replace", "-f", "-"].map(String::from));
    (args, Some(addrs.join("\n") + "\n"))
}

/// Extracts N from a `Token : N` line of `pfctl -E` output.
pub fn parse_token(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        let v = v.trim();
        (k.trim() == "Token" && !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            .then(|| v.to_string())
    })
}

/// Reads the `Status:` line of `pfctl -s info` output.
pub fn parse_enabled(text: &str) -> Option<bool> {
    let rest = text
        .lines()
        .find_map(|l| l.trim_start().strip_prefix("Status:"))?
        .trim_start();
    if rest.starts_with("Enabled") {
        Some(true)
    } else if rest.starts_with("Disabled") {
        Some(false)
    } else {
        None
    }
}

fn count_lines(text: &str) -> usize {
    text.lines().filter(|l| !l.trim().is_empty()).count()
}

/// Address argument for `-k`: single hosts lose their `/32` or `/128`.
pub fn kill_arg(addr: &str) -> &str {
    addr.strip_suffix("/32")
        .or_else(|| addr.strip_suffix("/128"))
        .unwrap_or(addr)
}

impl Pf for PfCtl {
    fn load_main(&mut self, text: &str) -> Result<(), String> {
        run(&["-f", "-"], Some(text)).map(|_| ())
    }

    fn enable(&mut self) -> Result<String, String> {
        let (so, se) = run(&["-E"], None)?;
        parse_token(&se)
            .or_else(|| parse_token(&so))
            .ok_or_else(|| "no pf token in pfctl -E output".to_string())
    }

    fn release(&mut self, token: &str) -> Result<(), String> {
        run(&["-X", token], None).map(|_| ())
    }

    fn load_anchor(&mut self, text: &str) -> Result<(), String> {
        run(&["-a", ANCHOR, "-f", "-"], Some(text)).map(|_| ())
    }

    fn replace_table(&mut self, table: &str, addrs: &[String]) -> Result<(), String> {
        let (args, stdin) = table_args(table, addrs);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run(&args, stdin.as_deref()).map(|_| ())
    }

    fn kill_states_to(&mut self, addr: &str) -> Result<(), String> {
        let any = if addr.contains(':') {
            "::/0"
        } else {
            "0.0.0.0/0"
        };
        run(&["-k", any, "-k", kill_arg(addr)], None).map(|_| ())
    }

    fn anchor_referenced(&mut self) -> Result<bool, String> {
        let (so, _) = run(&["-sr"], None)?;
        Ok(so.contains(&format!("anchor \"{ANCHOR}\"")))
    }

    fn is_enabled(&mut self) -> Result<bool, String> {
        let (so, _) = run(&["-s", "info"], None)?;
        parse_enabled(&so).ok_or_else(|| "no Status line in pfctl -s info".to_string())
    }

    fn anchor_rule_count(&mut self) -> Result<usize, String> {
        let (so, _) = run(&["-a", ANCHOR, "-sr"], None)?;
        Ok(count_lines(&so))
    }

    fn table_len(&mut self, table: &str) -> Result<usize, String> {
        match run(&["-a", ANCHOR, "-t", table, "-T", "show"], None) {
            Ok((so, _)) => Ok(count_lines(&so)),
            Err(e) if e.contains("does not exist") => Ok(0),
            Err(e) => Err(e),
        }
    }
}

/// Records mutating calls; queries are answered from the simulated pf state
/// below and are not recorded.
#[cfg(test)]
#[derive(Default)]
pub struct FakePf {
    pub calls: Vec<String>,
    pub referenced: bool,
    /// Call-string prefixes; the next call matching one fails (once, unrecorded).
    pub fail_on: Vec<String>,
    /// Simulates `pfctl -d` by another program.
    pub disabled: bool,
    /// Rules in the anchor, as set by the last successful load_anchor.
    pub anchor_rules: usize,
    /// Table sizes, as set by the last successful replace_table.
    pub tables: std::collections::BTreeMap<String, usize>,
    /// Number of read-only queries made.
    pub queries: usize,
}

#[cfg(test)]
impl FakePf {
    fn rec(&mut self, s: String) -> Result<(), String> {
        if let Some(i) = self.fail_on.iter().position(|p| s.starts_with(p.as_str())) {
            self.fail_on.remove(i);
            return Err(format!("injected failure: {s}"));
        }
        self.calls.push(s);
        Ok(())
    }
}

#[cfg(test)]
impl Pf for FakePf {
    fn load_main(&mut self, _text: &str) -> Result<(), String> {
        self.rec("load_main".into())
    }
    fn enable(&mut self) -> Result<String, String> {
        self.calls.push("enable".into());
        self.disabled = false;
        Ok("1".into())
    }
    fn release(&mut self, token: &str) -> Result<(), String> {
        self.rec(format!("release:{token}"))
    }
    fn load_anchor(&mut self, text: &str) -> Result<(), String> {
        let kind = if text.contains("block return out quick on !") {
            "allowed"
        } else if text.contains("block return") {
            "blocked"
        } else {
            "empty"
        };
        self.rec(format!("load_anchor:{kind}"))?;
        self.anchor_rules = match kind {
            "allowed" => 2,
            "blocked" => 1,
            _ => 0,
        };
        Ok(())
    }
    fn replace_table(&mut self, table: &str, addrs: &[String]) -> Result<(), String> {
        self.rec(format!("table:{table}:{}", addrs.join(",")))?;
        self.tables.insert(table.to_string(), addrs.len());
        Ok(())
    }
    fn kill_states_to(&mut self, addr: &str) -> Result<(), String> {
        self.rec(format!("kill:{addr}"))
    }
    fn anchor_referenced(&mut self) -> Result<bool, String> {
        self.queries += 1;
        Ok(self.referenced)
    }
    fn is_enabled(&mut self) -> Result<bool, String> {
        self.queries += 1;
        Ok(!self.disabled)
    }
    fn anchor_rule_count(&mut self) -> Result<usize, String> {
        self.queries += 1;
        Ok(self.anchor_rules)
    }
    fn table_len(&mut self, table: &str) -> Result<usize, String> {
        self.queries += 1;
        Ok(self.tables.get(table).copied().unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_parsing() {
        assert_eq!(
            parse_token("pf enabled\nToken : 12345\n"),
            Some("12345".into())
        );
        assert_eq!(parse_token("nothing"), None);
        assert_eq!(parse_token("Token : abc"), None);
    }

    #[test]
    fn replace_table_uses_stdin_no_temp_file() {
        let (args, stdin) = table_args("eg_v4", &["1.2.3.4/32".into(), "10.0.0.0/8".into()]);
        assert_eq!(
            args,
            ["-a", "exitguard", "-t", "eg_v4", "-T", "replace", "-f", "-"]
        );
        assert_eq!(stdin.as_deref(), Some("1.2.3.4/32\n10.0.0.0/8\n"));
        let (args, stdin) = table_args("eg_v6", &[]);
        assert_eq!(args, ["-a", "exitguard", "-t", "eg_v6", "-T", "flush"]);
        assert_eq!(stdin, None);
    }

    #[test]
    fn enabled_status_parsing() {
        let on = "Status: Enabled for 0 days 00:01:02           Debug: Urgent\n\nState Table\n";
        assert_eq!(parse_enabled(on), Some(true));
        assert_eq!(
            parse_enabled("No ALTQ support in kernel\nStatus: Disabled for 0 days\n"),
            Some(false)
        );
        assert_eq!(parse_enabled("garbage"), None);
        assert_eq!(count_lines("a\n\n  b\n"), 2);
    }

    #[test]
    fn kill_arg_strips_host_masks_only() {
        assert_eq!(kill_arg("1.2.3.4/32"), "1.2.3.4");
        assert_eq!(kill_arg("2606::1/128"), "2606::1");
        assert_eq!(kill_arg("10.0.0.0/8"), "10.0.0.0/8");
    }
}
