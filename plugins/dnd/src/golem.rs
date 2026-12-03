//! What makes an actor a golem: a read-only pi that runs one standing prompt on a schedule, until
//! its deadline or its maker's end.
//!
//! A [`Golem`] is the data of [`Supervision::Golem`](crate::actor::Supervision::Golem): its maker,
//! the model it's locked to, its prompt, and its schedule. The [`Timing`] a maker asks for is three
//! [`Span`]s, each with a default, so no golem runs without a timeout or a deadline. The daemon
//! keeps the schedule in the golem, so it's saved with the actor: [`is_due`](Golem::is_due) says
//! when the prompt goes out again, [`ticked`](Golem::ticked) moves the schedule on, and
//! [`is_over`](Golem::is_over) says when the daemon closes it. The golem's pi gets its
//! [`timeout`](Golem::timeout) in the supervision line and aborts a run that lasts that long.

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::str::FromStr;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::actor::ActorId;
use crate::command::Model;

/// A length of time as a maker writes it: a positive whole number and a unit, `s`, `m` or `h`, as
/// in `30s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Span(Duration);

impl Span {
    pub fn as_duration(self) -> Duration {
        self.0
    }
}

impl FromStr for Span {
    type Err = SpanError;

    fn from_str(span: &str) -> Result<Self, Self::Err> {
        let invalid = || SpanError(span.to_owned());
        let (number, seconds) = [("s", 1), ("m", 60), ("h", 3600)]
            .into_iter()
            .find_map(|(unit, seconds)| Some((span.strip_suffix(unit)?, seconds)))
            .ok_or_else(invalid)?;
        if !number.bytes().all(|digit| digit.is_ascii_digit()) {
            return Err(invalid());
        }

        // A u32 keeps every deadline within what a SystemTime holds.
        match number.parse::<u32>() {
            Ok(0) | Err(_) => Err(invalid()),
            Ok(number) => Ok(Self(Duration::from_secs(u64::from(number) * seconds))),
        }
    }
}

/// The largest unit that divides it whole: `120s` writes as `2m`.
impl Display for Span {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let seconds = self.0.as_secs();
        match (seconds % 3600, seconds % 60) {
            (0, _) => write!(f, "{}h", seconds / 3600),
            (_, 0) => write!(f, "{}m", seconds / 60),
            _ => write!(f, "{seconds}s"),
        }
    }
}

impl TryFrom<String> for Span {
    type Error = SpanError;

    fn try_from(span: String) -> Result<Self, Self::Error> {
        span.parse()
    }
}

impl From<Span> for String {
    fn from(span: Span) -> Self {
        span.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanError(String);

impl Display for SpanError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} isn't a duration: a positive number and s, m or h, as in 30s",
            self.0
        )
    }
}

impl Error for SpanError {}

/// What a maker sets about a golem's time. Each has a default when absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Timing {
    /// How often it ticks.
    pub every: Span,
    /// How long one tick may run before its pi aborts it.
    pub timeout: Span,
    /// How long after it's made the daemon closes it.
    pub until: Span,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            every: Span(Duration::from_secs(5 * 60)),
            timeout: Span(Duration::from_secs(30)),
            until: Span(Duration::from_secs(2 * 3600)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Golem {
    maker: ActorId,
    /// Locked for its whole life: its pi sets it back when anything changes it.
    model: Model,
    /// Delivered as input from its maker on every tick.
    prompt: String,
    timeout: Span,
    every: Span,
    /// The deadline, when the daemon closes it.
    until: SystemTime,
    /// When its next tick falls due.
    next: SystemTime,
}

impl Golem {
    /// A golem made at `now`, whose first tick the daemon sends at once, so the next falls due
    /// `every` later.
    pub fn new(
        maker: ActorId,
        model: Model,
        prompt: String,
        timing: Timing,
        now: SystemTime,
    ) -> Self {
        Self {
            maker,
            model,
            prompt,
            timeout: timing.timeout,
            every: timing.every,
            until: now + timing.until.as_duration(),
            next: now + timing.every.as_duration(),
        }
    }

    pub fn maker(&self) -> &ActorId {
        &self.maker
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn timeout(&self) -> Span {
        self.timeout
    }

    pub fn is_due(&self, now: SystemTime) -> bool {
        now >= self.next
    }

    /// Whether the daemon closes it: its deadline has come.
    pub fn is_over(&self, now: SystemTime) -> bool {
        now >= self.until
    }

    /// A tick fell due at `now`, whether it was sent or skipped: the next is `every` from now, so
    /// a daemon that was down sends one tick, not each it missed.
    pub fn ticked(&mut self, now: SystemTime) {
        self.next = now + self.every.as_duration();
    }

    /// When the daemon next has something to do for it: its next tick, or its deadline if that
    /// comes first.
    pub fn next_wake(&self) -> SystemTime {
        self.next.min(self.until)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use crate::test_helpers::id;

    use super::{Golem, Span, SpanError, Timing};

    fn secs(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn golem(now: u64) -> Golem {
        Golem::new(
            id(1),
            "anthropic/claude-haiku-5-5"
                .parse()
                .expect("a model with a provider"),
            "check the build".to_owned(),
            Timing::default(),
            at(now),
        )
    }

    #[test]
    fn a_span_is_a_positive_whole_number_and_a_unit() {
        let cases = [
            ("30s", Ok(secs(30))),
            ("5m", Ok(secs(300))),
            ("2h", Ok(secs(7200))),
            ("90s", Ok(secs(90))),
            ("0s", Err(SpanError("0s".to_owned()))),
            ("5", Err(SpanError("5".to_owned()))),
            ("m", Err(SpanError("m".to_owned()))),
            ("5d", Err(SpanError("5d".to_owned()))),
            ("-5m", Err(SpanError("-5m".to_owned()))),
            ("1.5h", Err(SpanError("1.5h".to_owned()))),
            (" 5m", Err(SpanError(" 5m".to_owned()))),
            ("5 m", Err(SpanError("5 m".to_owned()))),
            ("", Err(SpanError(String::new()))),
        ];

        for (input, expected) in cases {
            let observed = input.parse::<Span>().map(Span::as_duration);
            assert_eq!((input, observed), (input, expected));
        }
    }

    #[test]
    fn a_span_writes_in_the_largest_unit_that_divides_it_whole() {
        let cases = [
            (30, "30s"),
            (90, "90s"),
            (120, "2m"),
            (3600, "1h"),
            (7200, "2h"),
        ];

        for (seconds, written) in cases {
            let span = Span(secs(seconds));
            assert_eq!(
                (seconds, span.to_string(), written.parse::<Span>()),
                (seconds, written.to_owned(), Ok(span))
            );
        }
    }

    #[test]
    fn timing_defaults_to_five_minutes_thirty_seconds_and_two_hours() {
        let cases = [
            ("nothing set", "{}", Timing::default()),
            (
                "one set",
                r#"{"every":"1m"}"#,
                Timing {
                    every: Span(secs(60)),
                    ..Timing::default()
                },
            ),
        ];

        for (case, json, expected) in cases {
            let timing: Timing = serde_json::from_str(json).expect("timing parses");
            assert_eq!((case, timing), (case, expected));
        }
        assert_eq!(
            (
                Timing::default().every.as_duration(),
                Timing::default().timeout.as_duration(),
                Timing::default().until.as_duration()
            ),
            (secs(300), secs(30), secs(7200))
        );
    }

    #[test]
    fn a_golem_ticks_every_period_after_the_last_tick_and_ends_at_its_deadline() {
        let mut golem = golem(1000);

        let cases = [
            ("just made", 1000, false, false),
            ("a moment before the first", 1000 + 299, false, false),
            ("when the first falls due", 1000 + 300, true, false),
            ("a moment before the deadline", 1000 + 7199, true, false),
            ("at the deadline", 1000 + 7200, true, true),
        ];

        for (case, now, due, over) in cases {
            assert_eq!(
                (case, golem.is_due(at(now)), golem.is_over(at(now))),
                (case, due, over)
            );
        }

        golem.ticked(at(1400));

        assert_eq!(
            (golem.is_due(at(1400 + 299)), golem.is_due(at(1400 + 300))),
            (false, true)
        );
    }

    #[test]
    fn a_golem_wakes_for_its_next_tick_or_its_deadline_whichever_is_first() {
        let mut golem = golem(1000);
        assert_eq!(golem.next_wake(), at(1300));

        golem.ticked(at(1000 + 7000));
        assert_eq!(golem.next_wake(), at(1000 + 7200));
    }
}
