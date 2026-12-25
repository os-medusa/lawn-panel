// SPDX-License-Identifier: MIT
//! Calendar data only: local civil dates, a Monday-first fixed six-week grid,
//! and month navigation that does not drift across short months.
use jiff::{Span, civil::Date};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthCalendar {
    month: Date,
    selected: Date,
    today: Date,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day {
    pub date: Date,
    pub in_month: bool,
    pub selected: bool,
    pub today: bool,
}
impl MonthCalendar {
    pub fn new(today: Date) -> Self {
        Self {
            month: today.first_of_month(),
            selected: today,
            today,
        }
    }
    pub fn month(&self) -> Date {
        self.month
    }
    pub fn selected(&self) -> Date {
        self.selected
    }
    pub fn label(&self) -> String {
        format!("{:04}-{:02}", self.month.year(), self.month.month())
    }
    pub fn select(&mut self, date: Date) {
        self.selected = date;
        self.month = date.first_of_month();
    }
    pub fn go_today(&mut self) {
        self.select(self.today);
    }
    /// Update today's marker while preserving the user's selected date/month.
    pub fn set_today(&mut self, date: Date) {
        self.today = date;
    }
    pub fn previous_month(&mut self) -> bool {
        match self.month.yesterday() {
            Ok(date) => {
                self.month = date.first_of_month();
                true
            }
            Err(_) => false,
        }
    }
    pub fn next_month(&mut self) -> bool {
        match self.month.last_of_month().tomorrow() {
            Ok(date) => {
                self.month = date;
                true
            }
            Err(_) => false,
        }
    }
    pub fn cells(&self) -> [Option<Day>; 42] {
        let first = self.month;
        let weekday = i64::from(first.weekday().to_monday_zero_offset());
        std::array::from_fn(|index| {
            let date = first
                .checked_add(Span::new().days(index as i64 - weekday))
                .ok()?;
            Some(Day {
                date,
                in_month: date.first_of_month() == self.month,
                selected: date == self.selected,
                today: date == self.today,
            })
        })
    }
}

/// Native surface opening is asynchronous. The controller holds its slot
/// until a close acknowledgement and fences a late open after parent teardown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopupPhase<H> {
    Closed,
    Opening { desired: bool },
    Open(H),
    Closing(H),
    Dead,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupAction<H> {
    Open,
    Close(H),
    Wait,
}
#[derive(Clone, Debug)]
pub struct PopupGate<H> {
    phase: PopupPhase<H>,
}
impl<H> Default for PopupGate<H> {
    fn default() -> Self {
        Self {
            phase: PopupPhase::Closed,
        }
    }
}
impl<H: Copy + Eq> PopupGate<H> {
    pub fn toggle(&mut self) -> PopupAction<H> {
        match self.phase {
            PopupPhase::Closed => {
                self.phase = PopupPhase::Opening { desired: true };
                PopupAction::Open
            }
            PopupPhase::Opening { desired } => {
                self.phase = PopupPhase::Opening { desired: !desired };
                PopupAction::Wait
            }
            PopupPhase::Open(handle) => {
                self.phase = PopupPhase::Closing(handle);
                PopupAction::Close(handle)
            }
            PopupPhase::Closing(_) | PopupPhase::Dead => PopupAction::Wait,
        }
    }
    /// Dismiss without toggling a cancelled open back on.
    pub fn dismiss(&mut self) -> PopupAction<H> {
        match self.phase {
            PopupPhase::Opening { .. } => {
                self.phase = PopupPhase::Opening { desired: false };
                PopupAction::Wait
            }
            PopupPhase::Open(handle) => {
                self.phase = PopupPhase::Closing(handle);
                PopupAction::Close(handle)
            }
            _ => PopupAction::Wait,
        }
    }
    /// True means the caller should keep the successfully created child.
    /// False means it must close the late/unwanted child immediately.
    pub fn opened(&mut self, handle: H) -> bool {
        match self.phase {
            PopupPhase::Opening { desired: true } => {
                self.phase = PopupPhase::Open(handle);
                true
            }
            PopupPhase::Opening { desired: false } => {
                self.phase = PopupPhase::Closing(handle);
                false
            }
            _ => false,
        }
    }
    /// True means the user still wanted the failed request (surface error).
    pub fn failed(&mut self) -> bool {
        match self.phase {
            PopupPhase::Opening { desired } => {
                self.phase = PopupPhase::Closed;
                desired
            }
            _ => false,
        }
    }
    pub fn is_closed(&self) -> bool {
        matches!(self.phase, PopupPhase::Closed)
    }
    pub fn visible(&self) -> Option<H> {
        match self.phase {
            PopupPhase::Open(h) => Some(h),
            _ => None,
        }
    }
    pub fn handle(&self) -> Option<H> {
        match self.phase {
            PopupPhase::Open(h) | PopupPhase::Closing(h) => Some(h),
            _ => None,
        }
    }
    pub fn closed(&mut self, handle: H) -> bool {
        if self.handle() == Some(handle) {
            self.phase = PopupPhase::Closed;
            true
        } else {
            false
        }
    }
    /// Final owner release. Only a live child's close has not been requested.
    pub fn retire(&mut self) -> Option<H> {
        let handle = self.visible();
        self.phase = PopupPhase::Dead;
        handle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn popup_gate_serializes_open_close_and_ignores_stale_ack() {
        let mut gate = PopupGate::<u64>::default();
        assert_eq!(gate.toggle(), PopupAction::Open);
        assert_eq!(gate.toggle(), PopupAction::Wait); // second click cancels
        assert!(!gate.opened(1));
        assert_eq!(gate.toggle(), PopupAction::Wait); // close still pending
        assert!(!gate.closed(99));
        assert!(gate.closed(1));
        assert_eq!(gate.toggle(), PopupAction::Open);
        assert!(gate.opened(2));
        assert_eq!(gate.visible(), Some(2));
        assert_eq!(gate.toggle(), PopupAction::Close(2));
        assert_eq!(gate.toggle(), PopupAction::Wait);
        assert!(gate.closed(2));
        assert_eq!(gate.toggle(), PopupAction::Open);
        assert!(gate.failed());
        assert_eq!(gate.toggle(), PopupAction::Open);
    }
    #[test]
    fn popup_gate_retires_before_late_async_completion() {
        let mut gate = PopupGate::<u64>::default();
        assert_eq!(gate.toggle(), PopupAction::Open);
        assert_eq!(gate.retire(), None);
        assert!(!gate.opened(7)); // caller must dispose late child
        assert_eq!(gate.toggle(), PopupAction::Wait);
        assert!(!gate.failed());
        let mut gate = PopupGate::<u64>::default();
        assert_eq!(gate.toggle(), PopupAction::Open);
        assert!(gate.opened(8));
        assert_eq!(gate.retire(), Some(8));
        assert_eq!(gate.toggle(), PopupAction::Wait);
        assert_eq!(gate.retire(), None);
    }

    #[test]
    fn leap_february_and_monday_grid() {
        let cal = MonthCalendar::new(date(2024, 2, 29));
        let cells = cal.cells();
        assert_eq!(cells[0].unwrap().date, date(2024, 1, 29));
        assert_eq!(cells[3].unwrap().date, date(2024, 2, 1));
        assert_eq!(cells.iter().flatten().filter(|d| d.in_month).count(), 29);
        let selected = cells.iter().flatten().find(|d| d.selected).unwrap();
        assert_eq!(selected.date, date(2024, 2, 29));
        assert!(selected.today);
        assert_eq!(cells[41].unwrap().date, date(2024, 3, 10));
    }
    #[test]
    fn navigation_across_december_and_short_months_preserves_selection() {
        let mut cal = MonthCalendar::new(date(2025, 12, 31));
        assert!(cal.next_month());
        assert_eq!(cal.month(), date(2026, 1, 1));
        assert!(cal.next_month());
        assert_eq!(cal.month(), date(2026, 2, 1));
        assert_eq!(cal.selected(), date(2025, 12, 31));
        assert!(cal.previous_month());
        assert!(cal.previous_month());
        assert_eq!(cal.month(), date(2025, 12, 1));
        cal.select(date(2026, 1, 4));
        assert_eq!(cal.month(), date(2026, 1, 1));
        cal.go_today();
        assert_eq!(cal.selected(), date(2025, 12, 31));
    }
    #[test]
    fn today_marker_refreshes_without_stealing_user_selection() {
        let mut cal = MonthCalendar::new(date(2026, 1, 1));
        cal.select(date(2026, 2, 12));
        cal.set_today(date(2026, 1, 2));
        assert_eq!(cal.selected(), date(2026, 2, 12));
        cal.go_today();
        assert_eq!(cal.selected(), date(2026, 1, 2));
    }
    #[test]
    fn supported_date_boundaries_do_not_overflow() {
        let mut min = MonthCalendar::new(Date::MIN);
        assert!(!min.previous_month());
        assert!(min.cells().iter().flatten().any(|d| d.date == Date::MIN));
        let mut max = MonthCalendar::new(Date::MAX);
        assert!(!max.next_month());
        assert!(max.cells().iter().flatten().any(|d| d.date == Date::MAX));
        assert!(max.cells().iter().any(Option::is_none));
    }
}
