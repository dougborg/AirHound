//! Bounded UART protocol shared by the M5 and its owner. Settings are volatile.
use core::fmt::Write;
use heapless::String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Automatic,
    Fixed(u8),
    Rotating {
        channels: [u8; 3],
        len: u8,
        dwell_ms: u16,
    },
}

impl Plan {
    pub fn rotation(input: &[u8], dwell_ms: u16) -> Option<Self> {
        if !(2..=3).contains(&input.len())
            || !(250..=60000).contains(&dwell_ms)
            || input
                .iter()
                .enumerate()
                .any(|(i, c)| !(37..=39).contains(c) || input[..i].contains(c))
        {
            return None;
        }
        let mut channels = [0; 3];
        channels[..input.len()].copy_from_slice(input);
        Some(Self::Rotating {
            channels,
            len: input.len() as u8,
            dwell_ms,
        })
    }

    pub fn channel(self, index: u8) -> Option<u8> {
        match self {
            Self::Automatic => None,
            Self::Fixed(ch) => Some(ch),
            Self::Rotating {
                channels,
                len: len @ 2..=3,
                ..
            } => Some(channels[(index % len) as usize]),
            _ => None,
        }
    }

    /// Invalidate a truncated command left by a previous owner before sending.
    pub fn command(self, token: u32) -> String<48> {
        let mut out = String::new();
        write!(out, "#\n!AH1:{token:08x}:").unwrap();
        match self {
            Self::Automatic => out.push_str("0:0\n").unwrap(),
            Self::Fixed(ch) => writeln!(out, "{ch}:0").unwrap(),
            Self::Rotating {
                channels,
                len,
                dwell_ms,
            } => {
                for (i, c) in channels.iter().take(len.into()).enumerate() {
                    if i > 0 {
                        out.push(',').unwrap();
                    }
                    write!(out, "{c}").unwrap();
                }
                writeln!(out, ":{dwell_ms}").unwrap();
            }
        }
        out
    }

    pub fn ack(self, token: u32) -> String<80> {
        let mut out = String::new();
        write!(
            out,
            "INFO - applied {}",
            self.command(token)[2..].trim_end()
        )
        .unwrap();
        out
    }

    fn decode(line: &str) -> Option<(Self, u32)> {
        let (id, body) = line.strip_prefix("!AH1:")?.split_once(':')?;
        let token = u32::from_str_radix(id, 16).ok()?;
        let (list, dwell) = body.split_once(':')?;
        let mut values = heapless::Vec::<u8, 3>::new();
        for item in list.split(',') {
            values.push(item.parse().ok()?).ok()?;
        }
        let plan = match (values.as_slice(), dwell.parse::<u16>().ok()?) {
            ([0], 0) => Self::Automatic,
            ([ch @ 37..=39], 0) => Self::Fixed(*ch),
            (channels, ms) => Self::rotation(channels, ms)?,
        };
        (plan.command(token)[2..].trim_end() == line).then_some((plan, token))
    }
}

#[derive(Default)]
pub struct Decoder {
    bytes: heapless::Vec<u8, 48>,
    invalid: bool,
}

impl Decoder {
    pub fn discard_line(&mut self) {
        self.invalid = true;
    }
    pub fn push(&mut self, b: u8) -> Option<(Plan, u32)> {
        if b != b'\n' {
            self.invalid |= self.bytes.push(b).is_err();
            return None;
        }
        let result = if self.invalid {
            None
        } else {
            core::str::from_utf8(&self.bytes)
                .ok()
                .and_then(Plan::decode)
        };
        self.bytes.clear();
        self.invalid = false;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_and_rotation() {
        let mut rx = Decoder::default();
        let rotate = Plan::rotation(&[39, 37, 38], 250).unwrap();
        for plan in [
            Plan::Automatic,
            Plan::Fixed(38),
            rotate,
            Plan::rotation(&[39, 38], 60000).unwrap(),
        ] {
            let mut bytes = plan.command(u32::MAX);
            bytes.pop();
            for b in bytes.bytes() {
                assert_eq!(rx.push(b), None);
            }
            assert_eq!(rx.push(b'\n'), Some((plan, u32::MAX)));
        }
        assert_eq!(
            Plan::Fixed(37).ack(1).as_str(),
            "INFO - applied !AH1:00000001:37:0"
        );
        assert_eq!(
            [0, 1, 2, 3].map(|i| rotate.channel(i)),
            [Some(39), Some(37), Some(38), Some(39)]
        );
    }
    #[test]
    fn refuse_corrupt_or_ambiguous_lines() {
        for suffix in [
            "37:250",
            "40:0",
            "37,37:500",
            "37,38:249",
            "38,39:60001",
            "0,38:250",
            "037:0",
            "37:0:",
            "37,38,39,37:1000",
        ] {
            assert!(Plan::decode(&std::format!("!AH1:00000001:{suffix}")).is_none());
        }
        let mut rx = Decoder::default();
        let cmd = Plan::Fixed(39).command(5);
        assert!(core::iter::repeat_n(0xff, 64)
            .chain(cmd[2..].bytes())
            .all(|b| rx.push(b).is_none()));
        rx.discard_line();
        assert!(cmd[2..].bytes().all(|b| rx.push(b).is_none()));
        assert_eq!(
            cmd.bytes().find_map(|b| rx.push(b)),
            Some((Plan::Fixed(39), 5))
        );
    }
}
