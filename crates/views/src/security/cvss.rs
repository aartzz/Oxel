//! CVSS 3.1 base score calculation, vector parsing and formatting.

use std::fmt;

/// Attack Vector (`AV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AttackVector {
    #[default]
    Network,
    Adjacent,
    Local,
    Physical,
}

impl AttackVector {
    pub const ALL: [Self; 4] = [Self::Network, Self::Adjacent, Self::Local, Self::Physical];

    pub fn code(self) -> &'static str {
        match self {
            Self::Network => "N",
            Self::Adjacent => "A",
            Self::Local => "L",
            Self::Physical => "P",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Network => "Network",
            Self::Adjacent => "Adjacent",
            Self::Local => "Local",
            Self::Physical => "Physical",
        }
    }

    fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == code)
    }

    fn weight(self) -> f64 {
        match self {
            Self::Network => 0.85,
            Self::Adjacent => 0.62,
            Self::Local => 0.55,
            Self::Physical => 0.2,
        }
    }
}

/// Attack Complexity (`AC`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AttackComplexity {
    #[default]
    Low,
    High,
}

impl AttackComplexity {
    pub const ALL: [Self; 2] = [Self::Low, Self::High];

    pub fn code(self) -> &'static str {
        match self {
            Self::Low => "L",
            Self::High => "H",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::High => "High",
        }
    }

    fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == code)
    }

    fn weight(self) -> f64 {
        match self {
            Self::Low => 0.77,
            Self::High => 0.44,
        }
    }
}

/// Privileges Required (`PR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrivilegesRequired {
    #[default]
    None,
    Low,
    High,
}

impl PrivilegesRequired {
    pub const ALL: [Self; 3] = [Self::None, Self::Low, Self::High];

    pub fn code(self) -> &'static str {
        match self {
            Self::None => "N",
            Self::Low => "L",
            Self::High => "H",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Low => "Low",
            Self::High => "High",
        }
    }

    fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == code)
    }

    fn weight(self, scope: Scope) -> f64 {
        match (self, scope) {
            (Self::None, _) => 0.85,
            (Self::Low, Scope::Unchanged) => 0.62,
            (Self::Low, Scope::Changed) => 0.68,
            (Self::High, Scope::Unchanged) => 0.27,
            (Self::High, Scope::Changed) => 0.50,
        }
    }
}

/// User Interaction (`UI`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserInteraction {
    #[default]
    None,
    Required,
}

impl UserInteraction {
    pub const ALL: [Self; 2] = [Self::None, Self::Required];

    pub fn code(self) -> &'static str {
        match self {
            Self::None => "N",
            Self::Required => "R",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Required => "Required",
        }
    }

    fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == code)
    }

    fn weight(self) -> f64 {
        match self {
            Self::None => 0.85,
            Self::Required => 0.62,
        }
    }
}

/// Scope (`S`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    Unchanged,
    Changed,
}

impl Scope {
    pub const ALL: [Self; 2] = [Self::Unchanged, Self::Changed];

    pub fn code(self) -> &'static str {
        match self {
            Self::Unchanged => "U",
            Self::Changed => "C",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unchanged => "Unchanged",
            Self::Changed => "Changed",
        }
    }

    fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == code)
    }
}

/// Impact level shared by Confidentiality (`C`), Integrity (`I`), and Availability (`A`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Impact {
    #[default]
    None,
    Low,
    High,
}

impl Impact {
    pub const ALL: [Self; 3] = [Self::None, Self::Low, Self::High];

    pub fn code(self) -> &'static str {
        match self {
            Self::None => "N",
            Self::Low => "L",
            Self::High => "H",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Low => "Low",
            Self::High => "High",
        }
    }

    fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.code() == code)
    }

    fn weight(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Low => 0.22,
            Self::High => 0.56,
        }
    }
}

/// The eight base metrics of CVSS 3.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cvss31 {
    pub av: AttackVector,
    pub ac: AttackComplexity,
    pub pr: PrivilegesRequired,
    pub ui: UserInteraction,
    pub s: Scope,
    pub c: Impact,
    pub i: Impact,
    pub a: Impact,
}

/// CVSS 3.1 Appendix A `Roundup` function.
fn roundup(input: f64) -> f64 {
    let int_input = (input * 100_000.0).round() as i64;
    if int_input % 10_000 == 0 { (int_input as f64) / 100_000.0 } else { (((int_input / 10_000) + 1) as f64) / 10.0 }
}

impl Cvss31 {
    /// Parses a `CVSS:3.1/...` (or `CVSS:3.0/...`) vector string.
    pub fn parse(vector: &str) -> Option<Self> {
        let rest = vector.trim().strip_prefix("CVSS:3.1/").or_else(|| vector.trim().strip_prefix("CVSS:3.0/"))?;
        let (mut av, mut ac, mut pr, mut ui, mut s, mut c, mut i, mut a) =
            (None, None, None, None, None, None, None, None);
        for part in rest.split('/') {
            let (key, val) = part.split_once(':')?;
            match key {
                "AV" => av = AttackVector::parse(val),
                "AC" => ac = AttackComplexity::parse(val),
                "PR" => pr = PrivilegesRequired::parse(val),
                "UI" => ui = UserInteraction::parse(val),
                "S" => s = Scope::parse(val),
                "C" => c = Impact::parse(val),
                "I" => i = Impact::parse(val),
                "A" => a = Impact::parse(val),
                _ => return None,
            }
        }
        Some(Self { av: av?, ac: ac?, pr: pr?, ui: ui?, s: s?, c: c?, i: i?, a: a? })
    }

    /// Formats the canonical `CVSS:3.1/...` vector string.
    pub fn vector(&self) -> String {
        self.to_string()
    }

    /// Base score per the official CVSS 3.1 specification (`0.0` to `10.0`).
    pub fn score(&self) -> f64 {
        let iss = 1.0 - (1.0 - self.c.weight()) * (1.0 - self.i.weight()) * (1.0 - self.a.weight());
        let impact = match self.s {
            Scope::Unchanged => 6.42 * iss,
            Scope::Changed => 7.52 * (iss - 0.029) - 3.25 * (iss - 0.02).powf(15.0),
        };
        if impact <= 0.0 {
            return 0.0;
        }
        let exploitability = 8.22 * self.av.weight() * self.ac.weight() * self.pr.weight(self.s) * self.ui.weight();
        let raw = match self.s {
            Scope::Unchanged => (impact + exploitability).min(10.0),
            Scope::Changed => (1.08 * (impact + exploitability)).min(10.0),
        };
        roundup(raw)
    }

    /// Qualitative severity rating for the current base score.
    pub fn severity(&self) -> &'static str {
        let score = self.score();
        if score == 0.0 {
            "none"
        } else if score < 4.0 {
            "low"
        } else if score < 7.0 {
            "medium"
        } else if score < 9.0 {
            "high"
        } else {
            "critical"
        }
    }
}

impl fmt::Display for Cvss31 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "CVSS:3.1/AV:{}/AC:{}/PR:{}/UI:{}/S:{}/C:{}/I:{}/A:{}",
            self.av.code(),
            self.ac.code(),
            self.pr.code(),
            self.ui.code(),
            self.s.code(),
            self.c.code(),
            self.i.code(),
            self.a.code(),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn computes_official_cvss_31_base_scores() {
        let cases = [
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H", 9.8, "critical"),
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:C/C:L/I:L/A:N", 6.1, "medium"),
            ("CVSS:3.1/AV:L/AC:L/PR:L/UI:N/S:U/C:H/I:H/A:H", 7.8, "high"),
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:C/C:H/I:H/A:H", 10.0, "critical"),
            ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:N", 0.0, "none"),
        ];
        for (vec, expected_score, expected_sev) in cases {
            let parsed = Cvss31::parse(vec).unwrap();
            assert!((parsed.score() - expected_score).abs() < 1e-9, "{vec}: got {}", parsed.score());
            assert_eq!(parsed.severity(), expected_sev, "{vec}");
            assert_eq!(parsed.vector(), vec);
        }
    }

    #[test]
    fn rejects_malformed_vectors() {
        assert!(Cvss31::parse("CVSS:2.0/AV:N/AC:L/Au:N/C:P/I:P/A:P").is_none());
        assert!(Cvss31::parse("CVSS:3.1/AV:N/AC:L").is_none());
        assert!(Cvss31::parse("CVSS:3.1/AV:X/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H").is_none());
    }
}
