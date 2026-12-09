// SPDX-License-Identifier: MPL-2.0

//! The form for adding or editing a task, shown in the context drawer.

use super::form::{PlantingChoice, PlantingPicker, field, parse_date};
use crate::fl;
use crate::homestead::Area;
use crate::tasks::{GardenTask, Recurrence, TaskCategory};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, text_editor};

#[derive(Clone, Debug)]
pub enum Message {
    Title(String),
    Category(usize),
    Due(String),
    Today,
    Recurrence(usize),
    Area(usize),
    Planting(usize),
    Notes(text_editor::Action),
    Save,
    Cancel,
    Delete,
}

/// What the calendar page should do in response to an editor message.
pub enum Output {
    None,
    Save(GardenTask),
    Cancel,
    Delete(i64),
}

pub struct TaskEditor {
    task: GardenTask,
    title: String,
    category: usize,
    due: String,
    recurrence: usize,
    picker: PlantingPicker,
    notes: text_editor::Content,
    category_options: Vec<String>,
    recurrence_options: Vec<String>,
    error: Option<String>,
}

impl TaskEditor {
    pub fn new(task: &GardenTask, areas: &[Area], plantings: Vec<PlantingChoice>) -> Self {
        Self {
            title: task.title.clone(),
            category: TaskCategory::ALL
                .iter()
                .position(|c| *c == task.category)
                .unwrap_or(0),
            due: task
                .due_on
                .map_or_else(String::new, |date| date.to_string()),
            recurrence: Recurrence::ALL
                .iter()
                .position(|r| *r == task.recurrence)
                .unwrap_or(0),
            picker: PlantingPicker::new(areas, plantings, task.area_id, task.planting_id),
            notes: text_editor::Content::with_text(&task.notes),
            category_options: TaskCategory::ALL.iter().map(|c| c.label()).collect(),
            recurrence_options: Recurrence::ALL.iter().map(|r| r.label()).collect(),
            error: None,
            task: task.clone(),
        }
    }

    pub fn is_new(&self) -> bool {
        self.task.id == 0
    }

    pub fn update(&mut self, message: Message) -> Output {
        match message {
            Message::Title(title) => self.title = title,
            Message::Category(index) => self.category = index,
            Message::Due(due) => self.due = due,
            Message::Today => self.due = jiff::ZonedDateTime::now().date().to_string(),
            Message::Recurrence(index) => self.recurrence = index,
            Message::Area(index) => self.picker.select_area(index),
            Message::Planting(index) => self.picker.select_planting(index),
            Message::Notes(action) => self.notes.perform(action),
            Message::Save => match self.build() {
                Ok(task) => return Output::Save(task),
                Err(why) => self.error = Some(why),
            },
            Message::Cancel => return Output::Cancel,
            Message::Delete => {
                if !self.is_new() {
                    return Output::Delete(self.task.id);
                }
            }
        }
        Output::None
    }

    fn build(&self) -> Result<GardenTask, String> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err(fl!("task-error-title"));
        }
        Ok(GardenTask {
            title: title.to_string(),
            category: TaskCategory::ALL[self.category],
            due_on: parse_date(&self.due).map_err(|()| fl!("task-error-date"))?,
            recurrence: Recurrence::ALL[self.recurrence],
            area_id: self.picker.area_id(),
            planting_id: self.picker.planting_id(),
            notes: self.notes.text().trim().to_string(),
            ..self.task.clone()
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let mut content = widget::column::with_capacity(9).spacing(spacing.space_m);
        if let Some(why) = &self.error {
            content =
                content.push(widget::text::body(why.as_str()).class(cosmic::theme::Text::Accent));
        }

        content = content
            .push(field(
                fl!("task-title"),
                widget::text_input("", &self.title).on_input(Message::Title),
            ))
            .push(
                widget::row::with_capacity(2)
                    .spacing(spacing.space_s)
                    .push(field(
                        fl!("task-category"),
                        widget::dropdown(
                            &self.category_options,
                            Some(self.category),
                            Message::Category,
                        ),
                    ))
                    .push(field(
                        fl!("task-recurrence"),
                        widget::dropdown(
                            &self.recurrence_options,
                            Some(self.recurrence),
                            Message::Recurrence,
                        ),
                    )),
            )
            .push(field(
                fl!("task-due-on"),
                widget::row::with_capacity(2)
                    .spacing(spacing.space_xs)
                    .align_y(Alignment::Center)
                    .push(
                        widget::text_input("", &self.due)
                            .on_input(Message::Due)
                            .width(Length::Fixed(140.0)),
                    )
                    .push(widget::button::standard(fl!("calendar-today")).on_press(Message::Today)),
            ));
        let [area, planting] = self.picker.view(Message::Area, Message::Planting);
        content = content.push(area).push(planting);

        if TaskCategory::ALL[self.category] == TaskCategory::Plant
            && self.picker.planting_id().is_some()
        {
            content = content.push(widget::text::caption(fl!("task-plant-note")));
        }

        content
            .push(field(
                fl!("section-notes"),
                text_editor::text_editor(&self.notes)
                    .on_action(Message::Notes)
                    .height(Length::Fixed(120.0)),
            ))
            .into()
    }

    /// Buttons shown at the bottom of the drawer.
    pub fn footer(&self) -> Element<'_, Message> {
        let mut row = widget::row::with_capacity(4)
            .spacing(cosmic::theme::spacing().space_xs)
            .align_y(Alignment::Center);
        if !self.is_new() {
            row =
                row.push(widget::button::destructive(fl!("task-delete")).on_press(Message::Delete));
        }
        row.push(widget::space::horizontal())
            .push(widget::button::standard(fl!("cancel")).on_press(Message::Cancel))
            .push(widget::button::suggested(fl!("save")).on_press(Message::Save))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::form::tests::{areas, plantings};

    #[test]
    fn editing_round_trips_a_task() {
        let mut task = GardenTask::new("Plant fig".into());
        task.id = 4;
        task.category = TaskCategory::Plant;
        task.due_on = Some(jiff::civil::date(2027, 4, 1));
        task.recurrence = Recurrence::Yearly;
        task.area_id = Some(2);
        task.planting_id = Some(20);
        task.notes = "After frost.".into();

        let editor = TaskEditor::new(&task, &areas(), plantings());
        assert_eq!(editor.build().unwrap(), task);
    }

    #[test]
    fn titles_and_dates_are_validated() {
        let mut editor = TaskEditor::new(&GardenTask::new(String::new()), &areas(), plantings());
        assert!(editor.build().is_err());
        editor.title = "Mulch".into();
        editor.due = "soon".into();
        assert!(editor.build().is_err());
        editor.due = String::new();
        assert!(editor.build().is_ok());
    }
}
