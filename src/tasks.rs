// SPDX-License-Identifier: MPL-2.0

//! Garden tasks: things to do on the homestead, optionally dated and repeating.

use crate::plant::vocabulary;
use jiff::ToSpan;
use jiff::civil::Date;

vocabulary! {
    /// The kind of work a task involves.
    TaskCategory {
        Sow => "sow", "task-category-sow";
        Plant => "plant", "task-category-plant";
        Prune => "prune", "task-category-prune";
        Harvest => "harvest", "task-category-harvest";
        Water => "water", "task-category-water";
        Feed => "feed", "task-category-feed";
        Mulch => "mulch", "task-category-mulch";
        Maintain => "maintain", "task-category-maintain";
        Other => "other", "task-category-other";
    }
}

vocabulary! {
    /// How often a task repeats.
    Recurrence {
        Never => "never", "recurrence-never";
        Weekly => "weekly", "recurrence-weekly";
        Monthly => "monthly", "recurrence-monthly";
        Yearly => "yearly", "recurrence-yearly";
    }
}

impl Recurrence {
    /// The next occurrence after `date`, or `None` for tasks that don't repeat.
    #[must_use]
    pub fn next_after(self, date: Date) -> Option<Date> {
        let span = match self {
            Self::Never => return None,
            Self::Weekly => 1.week(),
            Self::Monthly => 1.month(),
            Self::Yearly => 1.year(),
        };
        date.checked_add(span).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GardenTask {
    pub id: i64,
    pub title: String,
    pub category: TaskCategory,
    pub notes: String,
    pub due_on: Option<Date>,
    pub done_on: Option<Date>,
    pub recurrence: Recurrence,
    pub area_id: Option<i64>,
    pub planting_id: Option<i64>,
}

impl GardenTask {
    #[must_use]
    pub fn new(title: String) -> Self {
        Self {
            id: 0,
            title,
            category: TaskCategory::Other,
            notes: String::new(),
            due_on: None,
            done_on: None,
            recurrence: Recurrence::Never,
            area_id: None,
            planting_id: None,
        }
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done_on.is_some()
    }

    /// The task to create when this one is completed on `done_on`, if it repeats. The
    /// next due date counts from the due date when there is one, so a task that was done
    /// late keeps its rhythm.
    #[must_use]
    pub fn next_occurrence(&self, done_on: Date) -> Option<Self> {
        let mut due = self.recurrence.next_after(self.due_on.unwrap_or(done_on))?;
        // Don't schedule the next one in the past if the task was very late.
        while due <= done_on {
            due = self.recurrence.next_after(due)?;
        }
        Some(Self {
            id: 0,
            due_on: Some(due),
            done_on: None,
            ..self.clone()
        })
    }
}

/// Where an open task belongs in the agenda, relative to today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgendaGroup {
    Overdue,
    Today,
    /// Due within the next week.
    ThisWeek,
    Later,
    Undated,
}

/// How many days ahead count as "this week".
const THIS_WEEK_DAYS: i32 = 7;

impl AgendaGroup {
    #[must_use]
    pub fn of(due_on: Option<Date>, today: Date) -> Self {
        let Some(due) = due_on else {
            return Self::Undated;
        };
        if due < today {
            Self::Overdue
        } else if due == today {
            Self::Today
        } else if today
            .checked_add(THIS_WEEK_DAYS.days())
            .is_ok_and(|week| due <= week)
        {
            Self::ThisWeek
        } else {
            Self::Later
        }
    }
}

/// The dates shown in a month grid: whole weeks, starting on `week_start`, covering
/// the month that contains `month`.
#[must_use]
pub fn month_grid(month: Date, week_start: jiff::civil::Weekday) -> Vec<Date> {
    let first = month.first_of_month();
    let last = month.last_of_month();
    let lead = (first.weekday().to_monday_zero_offset() - week_start.to_monday_zero_offset())
        .rem_euclid(7);
    let Ok(mut day) = first.checked_sub(i32::from(lead).days()) else {
        return Vec::new();
    };

    let mut days = Vec::with_capacity(42);
    while day <= last || days.len() % 7 != 0 {
        days.push(day);
        match day.tomorrow() {
            Ok(next) => day = next,
            Err(_) => break,
        }
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{Weekday, date};

    #[test]
    fn recurrence_steps_forward() {
        let day = date(2026, 1, 31);
        assert_eq!(Recurrence::Never.next_after(day), None);
        assert_eq!(Recurrence::Weekly.next_after(day), Some(date(2026, 2, 7)));
        assert_eq!(Recurrence::Monthly.next_after(day), Some(date(2026, 2, 28)));
        assert_eq!(Recurrence::Yearly.next_after(day), Some(date(2027, 1, 31)));
    }

    #[test]
    fn next_occurrence_keeps_rhythm_and_skips_the_past() {
        let mut task = GardenTask::new("Water".into());
        task.recurrence = Recurrence::Weekly;
        task.due_on = Some(date(2026, 6, 1));

        // Done on time: next week.
        let next = task.next_occurrence(date(2026, 6, 1)).unwrap();
        assert_eq!(next.due_on, Some(date(2026, 6, 8)));
        assert!(!next.is_done());

        // Done three weeks late: the next one is still in the future.
        let next = task.next_occurrence(date(2026, 6, 20)).unwrap();
        assert_eq!(next.due_on, Some(date(2026, 6, 22)));

        // Undated: counts from when it was done.
        task.due_on = None;
        let next = task.next_occurrence(date(2026, 6, 20)).unwrap();
        assert_eq!(next.due_on, Some(date(2026, 6, 27)));

        task.recurrence = Recurrence::Never;
        assert_eq!(task.next_occurrence(date(2026, 6, 20)), None);
    }

    #[test]
    fn agenda_groups() {
        let today = date(2026, 6, 10);
        assert_eq!(AgendaGroup::of(None, today), AgendaGroup::Undated);
        assert_eq!(
            AgendaGroup::of(Some(date(2026, 6, 9)), today),
            AgendaGroup::Overdue
        );
        assert_eq!(AgendaGroup::of(Some(today), today), AgendaGroup::Today);
        assert_eq!(
            AgendaGroup::of(Some(date(2026, 6, 17)), today),
            AgendaGroup::ThisWeek
        );
        assert_eq!(
            AgendaGroup::of(Some(date(2026, 6, 18)), today),
            AgendaGroup::Later
        );
    }

    #[test]
    fn month_grid_covers_whole_weeks() {
        // December 2026 starts on a Tuesday and ends on a Thursday.
        let grid = month_grid(date(2026, 12, 9), Weekday::Monday);
        assert_eq!(grid.first(), Some(&date(2026, 11, 30)));
        assert_eq!(grid.last(), Some(&date(2027, 1, 3)));
        assert_eq!(grid.len(), 35);

        let grid = month_grid(date(2026, 12, 9), Weekday::Sunday);
        assert_eq!(grid.first(), Some(&date(2026, 11, 29)));
        assert_eq!(grid.len() % 7, 0);
        assert_eq!(grid[0].weekday(), Weekday::Sunday);
    }
}
