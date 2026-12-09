// SPDX-License-Identifier: MPL-2.0

//! The calendar page: a month view and an agenda of garden tasks.

use super::form::{PlantingChoice, long_date, month_title, planting_label};
use super::journal::entry_summary;
use super::task_editor::{self, TaskEditor};
use crate::db::{self, Database};
use crate::fl;
use crate::homestead::{Homestead, Planting, PlantingStatus};
use crate::journal::JournalEntry;
use crate::plant::Plant;
use crate::tasks::{self, AgendaGroup, GardenTask, Recurrence, TaskCategory};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, icon, tooltip};
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use std::collections::{HashMap, HashSet};

/// The first day of the week in the month view.
const WEEK_START: Weekday = Weekday::Monday;

/// How many completed tasks to show.
const MAX_DONE_SHOWN: usize = 30;

type Loaded = (Vec<GardenTask>, Vec<Plant>, Homestead, Vec<JournalEntry>);

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Loaded, String>),
    PreviousMonth,
    NextMonth,
    Today,
    SelectDay(Date),
    ShowAll,
    ShowDone(bool),
    NewTask,
    EditTask(i64),
    ToggleDone(i64, bool),
    PlanPlanting(i64),
    Editor(task_editor::Message),
    /// Opens a journal entry on the journal page; handled by the app.
    ShowJournalEntry(i64),
}

pub use super::DrawerOutput as Output;

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct CalendarPage {
    db: Option<Database>,
    status: Status,
    tasks: Vec<GardenTask>,
    plants: Vec<Plant>,
    homestead: Homestead,
    journal: Vec<JournalEntry>,
    today: Date,
    /// Any day in the month being shown.
    month: Date,
    selected: Option<Date>,
    show_done: bool,
    editor: Option<TaskEditor>,
    error: Option<String>,
}

impl Default for CalendarPage {
    fn default() -> Self {
        let today = today();
        Self {
            db: None,
            status: Status::Loading,
            tasks: Vec::new(),
            plants: Vec::new(),
            homestead: Homestead::default(),
            journal: Vec::new(),
            today,
            month: today,
            selected: None,
            show_done: false,
            editor: None,
            error: None,
        }
    }
}

fn today() -> Date {
    jiff::ZonedDateTime::now().date()
}

/// Loads everything the page shows.
fn load(db: &Database) -> db::Result<Loaded> {
    Ok((
        db.tasks()?,
        db.all_plants()?,
        db.homestead()?,
        db.journal()?,
    ))
}

impl CalendarPage {
    /// Starts using the opened database and loads tasks from it.
    pub fn set_database(&mut self, db: Database) -> Task<Message> {
        self.db = Some(db);
        self.reload()
    }

    /// Shows that the database couldn't be opened.
    pub fn set_database_error(&mut self, why: String) {
        self.status = Status::Failed(why);
    }

    /// Reloads tasks, plants and the homestead, e.g. after they changed elsewhere.
    pub fn reload(&self) -> Task<Message> {
        self.change(|_| Ok(()))
    }

    /// Runs a change on a blocking thread, then reloads everything.
    fn change(
        &self,
        change: impl FnOnce(&Database) -> db::Result<()> + Send + 'static,
    ) -> Task<Message> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    change(&db)?;
                    load(&db)
                })
                .await
                .map_err(|why| why.to_string())?
                .map_err(|why| why.to_string())
            },
            Message::Loaded,
        )
    }

    fn planting(&self, id: i64) -> Option<&Planting> {
        self.homestead.plantings.iter().find(|p| p.id == id)
    }

    fn area_name(&self, id: i64) -> Option<&str> {
        self.homestead
            .areas
            .iter()
            .find(|area| area.id == id)
            .map(|area| area.name.as_str())
    }

    /// A planting's display name, with its variety.
    fn planting_label(&self, planting: &Planting) -> String {
        planting_label(planting, &self.plants)
    }

    fn open_editor(&mut self, task: &GardenTask) -> Output {
        let choices = self
            .homestead
            .plantings
            .iter()
            .filter(|p| p.status.is_current() || Some(p.id) == task.planting_id)
            .map(|p| PlantingChoice {
                id: p.id,
                area_id: p.area_id,
                plant_id: p.plant_id,
                label: self.planting_label(p),
            })
            .collect();
        self.editor = Some(TaskEditor::new(task, &self.homestead.areas, choices));
        Output::ShowDrawer
    }

    pub fn update(&mut self, message: Message) -> (Task<Message>, Output) {
        let task = match message {
            Message::Loaded(Ok((tasks, plants, homestead, journal))) => {
                self.tasks = tasks;
                self.journal = journal;
                self.plants = plants;
                self.homestead = homestead;
                self.today = today();
                self.status = Status::Ready;
                Task::none()
            }
            Message::Loaded(Err(why)) => {
                match self.status {
                    Status::Loading => self.status = Status::Failed(why),
                    _ => self.error = Some(fl!("calendar-save-error", error = why)),
                }
                Task::none()
            }
            Message::PreviousMonth => {
                self.month = shift_month(self.month, -1);
                Task::none()
            }
            Message::NextMonth => {
                self.month = shift_month(self.month, 1);
                Task::none()
            }
            Message::Today => {
                self.today = today();
                self.month = self.today;
                self.selected = None;
                Task::none()
            }
            Message::SelectDay(date) => {
                self.selected = (self.selected != Some(date)).then_some(date);
                if date.month() != self.month.month() || date.year() != self.month.year() {
                    self.month = date;
                }
                Task::none()
            }
            Message::ShowAll => {
                self.selected = None;
                Task::none()
            }
            Message::ShowDone(show) => {
                self.show_done = show;
                Task::none()
            }
            Message::NewTask => {
                let mut task = GardenTask::new(String::new());
                task.due_on = self.selected;
                return (Task::none(), self.open_editor(&task));
            }
            Message::EditTask(id) => {
                let Some(task) = self.tasks.iter().find(|t| t.id == id).cloned() else {
                    return (Task::none(), Output::None);
                };
                return (Task::none(), self.open_editor(&task));
            }
            Message::ToggleDone(id, done) => {
                let date = done.then(today);
                if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                    task.done_on = date;
                }
                self.change(move |db| db.set_task_done(id, date))
            }
            Message::PlanPlanting(planting_id) => {
                let Some(planting) = self.planting(planting_id) else {
                    return (Task::none(), Output::None);
                };
                let mut task = GardenTask::new(fl!(
                    "task-plant-title",
                    plant = self.planting_label(planting),
                    area = self.area_name(planting.area_id).unwrap_or_default()
                ));
                task.category = TaskCategory::Plant;
                task.area_id = Some(planting.area_id);
                task.planting_id = Some(planting.id);
                return (Task::none(), self.open_editor(&task));
            }
            Message::ShowJournalEntry(_) => Task::none(),
            Message::Editor(message) => return self.update_editor(message),
        };
        (task, Output::None)
    }

    fn update_editor(&mut self, message: task_editor::Message) -> (Task<Message>, Output) {
        let Some(editor) = &mut self.editor else {
            return (Task::none(), Output::None);
        };
        match editor.update(message) {
            task_editor::Output::None => (Task::none(), Output::None),
            task_editor::Output::Save(task) => {
                self.editor = None;
                let change = self.change(move |db| {
                    if task.id == 0 {
                        db.insert_task(&task).map(|_| ())
                    } else {
                        db.update_task(&task)
                    }
                });
                (change, Output::CloseDrawer)
            }
            task_editor::Output::Cancel => {
                self.editor = None;
                (Task::none(), Output::CloseDrawer)
            }
            task_editor::Output::Delete(id) => {
                self.editor = None;
                (
                    self.change(move |db| db.delete_task(id)),
                    Output::CloseDrawer,
                )
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content: Element<_> = match &self.status {
            Status::Loading => widget::text::body(fl!("calendar-loading")).into(),
            Status::Failed(why) => {
                widget::text::body(fl!("calendar-load-error", error = why.as_str())).into()
            }
            Status::Ready => {
                let spacing = cosmic::theme::spacing();
                let agenda: Element<_> = widget::scrollable(self.agenda_view())
                    .width(Length::FillPortion(3))
                    .height(Length::Fill)
                    .into();
                widget::row::with_capacity(2)
                    .push(self.month_view())
                    .push(agenda)
                    .spacing(spacing.space_l)
                    .height(Length::Fill)
                    .into()
            }
        };

        let mut page = widget::column::with_capacity(2)
            .spacing(cosmic::theme::spacing().space_s)
            .height(Length::Fill);
        if let Some(why) = &self.error {
            page = page.push(widget::text::body(why.as_str()));
        }
        page.push(content).into()
    }

    fn month_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let header = widget::row::with_capacity(5)
            .push(tooltip(
                widget::button::icon(icon::from_name("go-previous-symbolic"))
                    .on_press(Message::PreviousMonth),
                widget::text::body(fl!("calendar-previous-month")),
                tooltip::Position::Bottom,
            ))
            .push(tooltip(
                widget::button::icon(icon::from_name("go-next-symbolic"))
                    .on_press(Message::NextMonth),
                widget::text::body(fl!("calendar-next-month")),
                tooltip::Position::Bottom,
            ))
            .push(widget::text::title4(month_title(self.month)).width(Length::Fill))
            .push(widget::button::standard(fl!("calendar-today")).on_press(Message::Today))
            .push(
                widget::button::standard(fl!("task-new"))
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press_maybe(self.db.is_some().then_some(Message::NewTask)),
            )
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        // Open tasks and plantings per day.
        let mut tasks_on: HashMap<Date, usize> = HashMap::new();
        for task in self.tasks.iter().filter(|t| !t.is_done()) {
            if let Some(due) = task.due_on {
                *tasks_on.entry(due).or_default() += 1;
            }
        }
        let planted_on: HashSet<Date> = self
            .homestead
            .plantings
            .iter()
            .filter_map(|p| p.planted_on)
            .collect();
        let journal_on: HashSet<Date> = self.journal.iter().map(|entry| entry.date).collect();

        let weekdays = (0..7).fold(widget::row::with_capacity(7), |row, offset| {
            let day = (WEEK_START.to_monday_zero_offset() + offset).rem_euclid(7);
            row.push(
                widget::text::caption(weekday_label(day))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
            )
        });

        let grid = tasks::month_grid(self.month, WEEK_START);
        let weeks = grid.chunks(7).fold(
            widget::column::with_capacity(6).spacing(spacing.space_xxxs),
            |weeks, week| {
                let row = week.iter().fold(
                    widget::row::with_capacity(7).spacing(spacing.space_xxxs),
                    |row, &date| {
                        row.push(self.day_cell(
                            date,
                            tasks_on.get(&date).copied().unwrap_or(0),
                            planted_on.contains(&date),
                            journal_on.contains(&date),
                        ))
                    },
                );
                weeks.push(row)
            },
        );

        widget::column::with_capacity(3)
            .push(header)
            .push(weekdays)
            .push(weeks)
            .spacing(spacing.space_s)
            .width(Length::FillPortion(4))
            .into()
    }

    fn day_cell(
        &self,
        date: Date,
        tasks: usize,
        planted: bool,
        journal: bool,
    ) -> Element<'_, Message> {
        let in_month = date.month() == self.month.month();
        let number = date.day().to_string();
        let number: Element<_> = if date == self.today {
            widget::text::heading(number)
                .class(cosmic::theme::Text::Accent)
                .into()
        } else if in_month {
            widget::text::body(number).into()
        } else {
            widget::text::caption(number).into()
        };

        let mut marks = widget::row::with_capacity(2)
            .spacing(cosmic::theme::spacing().space_xxxs)
            .align_y(Alignment::Center);
        if tasks > 0 {
            marks = marks.push(widget::text::caption(fl!(
                "calendar-day-tasks",
                count = tasks
            )));
        }
        if planted {
            marks = marks.push(super::leaf_icon().icon().size(12));
        }
        if journal {
            marks = marks.push(
                icon::from_name("accessories-text-editor-symbolic")
                    .size(12)
                    .icon(),
            );
        }

        widget::button::custom(
            widget::column::with_capacity(2)
                .push(number)
                .push(marks)
                .spacing(cosmic::theme::spacing().space_xxxs)
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .class(cosmic::theme::Button::Text)
        .selected(self.selected == Some(date))
        .on_press(Message::SelectDay(date))
        .width(Length::Fill)
        .height(Length::Fixed(64.0))
        .into()
    }

    fn agenda_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(16).spacing(spacing.space_s);

        if let Some(day) = self.selected {
            return self.day_view(day);
        }

        // Open tasks grouped by when they're due.
        let mut groups: Vec<(AgendaGroup, Vec<&GardenTask>)> = Vec::new();
        for task in self.tasks.iter().filter(|t| !t.is_done()) {
            let group = AgendaGroup::of(task.due_on, self.today);
            match groups.iter_mut().find(|(g, _)| *g == group) {
                Some((_, tasks)) => tasks.push(task),
                None => groups.push((group, vec![task])),
            }
        }
        groups.sort_by_key(|(group, _)| *group);

        if groups.is_empty() {
            column = column.push(widget::text::body(fl!("agenda-empty")));
        }
        for (group, tasks) in groups {
            column = column
                .push(widget::text::heading(group_label(group)))
                .push(self.task_list(tasks));
        }

        // Planned plantings that nothing is scheduled for.
        let scheduled: HashSet<i64> = self
            .tasks
            .iter()
            .filter(|t| !t.is_done())
            .filter_map(|t| t.planting_id)
            .collect();
        let unscheduled: Vec<&Planting> = self
            .homestead
            .plantings
            .iter()
            .filter(|p| p.status == PlantingStatus::Planned && !scheduled.contains(&p.id))
            .collect();
        if !unscheduled.is_empty() {
            let list = unscheduled
                .iter()
                .fold(widget::list_column(), |list, planting| {
                    list.add(
                        widget::row::with_capacity(2)
                            .push(
                                widget::column::with_capacity(2)
                                    .push(widget::text::body(self.planting_label(planting)))
                                    .push(widget::text::caption(
                                        self.area_name(planting.area_id).unwrap_or_default(),
                                    ))
                                    .width(Length::Fill),
                            )
                            .push(
                                widget::button::standard(fl!("planned-planting-add-task"))
                                    .on_press(Message::PlanPlanting(planting.id)),
                            )
                            .align_y(Alignment::Center),
                    )
                });
            column = column
                .push(widget::text::heading(fl!("planned-plantings")))
                .push(list);
        }

        // Recently completed tasks.
        column = column.push(
            widget::checkbox(self.show_done)
                .label(fl!("agenda-show-done"))
                .on_toggle(Message::ShowDone),
        );
        if self.show_done {
            let mut done: Vec<&GardenTask> = self.tasks.iter().filter(|t| t.is_done()).collect();
            done.sort_by_key(|task| std::cmp::Reverse(task.done_on));
            done.truncate(MAX_DONE_SHOWN);
            if !done.is_empty() {
                column = column
                    .push(widget::text::heading(fl!("agenda-done")))
                    .push(self.task_list(done));
            }
        }

        column.into()
    }

    /// Tasks, plantings and journal entries on one day.
    fn day_view(&self, day: Date) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(8).spacing(spacing.space_s);
        column = column.push(
            widget::row::with_capacity(2)
                .push(widget::text::title4(long_date(day)).width(Length::Fill))
                .push(widget::button::text(fl!("calendar-show-all")).on_press(Message::ShowAll))
                .align_y(Alignment::Center),
        );
        let tasks: Vec<&GardenTask> = self
            .tasks
            .iter()
            .filter(|t| t.due_on == Some(day) || t.done_on == Some(day))
            .collect();
        let planted: Vec<&Planting> = self
            .homestead
            .plantings
            .iter()
            .filter(|p| p.planted_on == Some(day))
            .collect();
        let journal: Vec<&JournalEntry> = self
            .journal
            .iter()
            .filter(|entry| entry.date == day)
            .collect();
        if tasks.is_empty() && planted.is_empty() && journal.is_empty() {
            return column
                .push(widget::text::body(fl!("calendar-day-empty")))
                .into();
        }
        if !tasks.is_empty() {
            column = column.push(self.task_list(tasks));
        }
        for planting in planted {
            column = column.push(widget::text::body(fl!(
                "calendar-planted",
                plant = self.planting_label(planting),
                area = self.area_name(planting.area_id).unwrap_or_default()
            )));
        }
        if !journal.is_empty() {
            column =
                column
                    .push(widget::text::heading(fl!("journal")))
                    .push(
                        journal
                            .into_iter()
                            .fold(widget::list_column(), |list, entry| {
                                list.add(entry_summary(
                                    entry,
                                    false,
                                    Message::ShowJournalEntry(entry.id),
                                ))
                            }),
                    );
        }
        column.into()
    }

    fn task_list<'a>(&'a self, tasks: Vec<&'a GardenTask>) -> Element<'a, Message> {
        tasks
            .into_iter()
            .fold(widget::list_column(), |list, task| {
                list.add(self.task_row(task))
            })
            .into()
    }

    fn task_row<'a>(&'a self, task: &'a GardenTask) -> Element<'a, Message> {
        let mut details = vec![task.category.label()];
        match (task.done_on, task.due_on) {
            (Some(done), _) => details.push(fl!("task-done-on", date = long_date(done))),
            (None, Some(due)) => details.push(fl!("task-due", date = long_date(due))),
            (None, None) => {}
        }
        if task.recurrence != Recurrence::Never {
            details.push(task.recurrence.label());
        }
        if let Some(area) = task.area_id.and_then(|id| self.area_name(id)) {
            details.push(area.to_string());
        }
        if let Some(planting) = task.planting_id.and_then(|id| self.planting(id)) {
            details.push(self.planting_label(planting));
        }

        let id = task.id;
        widget::row::with_capacity(2)
            .push(tooltip(
                widget::checkbox(task.is_done())
                    .on_toggle(move |done| Message::ToggleDone(id, done)),
                widget::text::body(fl!("task-mark-done")),
                tooltip::Position::Right,
            ))
            .push(
                widget::button::custom(
                    widget::column::with_capacity(2)
                        .push(widget::text::body(task.title.as_str()))
                        .push(widget::text::caption(details.join(" · ")))
                        .width(Length::Fill),
                )
                .class(cosmic::theme::Button::Text)
                .on_press(Message::EditTask(id))
                .width(Length::Fill),
            )
            .spacing(cosmic::theme::spacing().space_xs)
            .align_y(Alignment::Center)
            .into()
    }

    /// The title of the task drawer.
    pub fn drawer_title(&self) -> String {
        match &self.editor {
            Some(editor) if editor.is_new() => fl!("task-new-title"),
            _ => fl!("task-edit-title"),
        }
    }

    /// The content of the task drawer.
    pub fn drawer_view(&self) -> Element<'_, Message> {
        match &self.editor {
            Some(editor) => editor.view().map(Message::Editor),
            None => widget::text::body("").into(),
        }
    }

    /// Buttons at the bottom of the task drawer.
    pub fn drawer_footer(&self) -> Option<Element<'_, Message>> {
        self.editor
            .as_ref()
            .map(|editor| editor.footer().map(Message::Editor))
    }

    /// Called when the user closes the drawer without saving.
    pub fn close_drawer(&mut self) {
        self.editor = None;
    }
}

/// The same day in a month `months` away (clamped to the month's length).
fn shift_month(date: Date, months: i32) -> Date {
    date.first_of_month()
        .checked_add(months.months())
        .unwrap_or(date)
}

/// A weekday's short name, from its Monday-based zero offset.
fn weekday_label(offset: i8) -> String {
    match offset {
        0 => fl!("weekday-1"),
        1 => fl!("weekday-2"),
        2 => fl!("weekday-3"),
        3 => fl!("weekday-4"),
        4 => fl!("weekday-5"),
        5 => fl!("weekday-6"),
        _ => fl!("weekday-7"),
    }
}

fn group_label(group: AgendaGroup) -> String {
    match group {
        AgendaGroup::Overdue => fl!("agenda-overdue"),
        AgendaGroup::Today => fl!("agenda-today"),
        AgendaGroup::ThisWeek => fl!("agenda-this-week"),
        AgendaGroup::Later => fl!("agenda-later"),
        AgendaGroup::Undated => fl!("agenda-undated"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn months_shift_from_the_first() {
        assert_eq!(shift_month(date(2026, 1, 31), 1), date(2026, 2, 1));
        assert_eq!(shift_month(date(2026, 1, 15), -1), date(2025, 12, 1));
    }
}
