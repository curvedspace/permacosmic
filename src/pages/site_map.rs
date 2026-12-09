// SPDX-License-Identifier: MPL-2.0

//! The site map page: area outlines and plantings drawn to scale.

use super::form::{field, planting_label};
use crate::db::{self, Database};
use crate::fl;
use crate::homestead::{Area, AreaKind, Homestead, Planting, PlantingStatus};
use crate::photo;
use crate::plant::Plant;
use crate::site_map::{
    Background, Pixels, Point, SiteMap, Viewport, contains, label_point, nice_length, polygon_area,
    snap,
};
use cosmic::dialog::file_chooser;
use cosmic::iced::widget::canvas::{self, Frame, Path, Stroke, Text, stroke};
use cosmic::iced::{Alignment, Color, Length, Rectangle, Size, alignment, keyboard, mouse};
use cosmic::prelude::*;
use cosmic::widget::{self, icon, image::Handle, tooltip};

/// How close, in pixels, a click must be to grab a corner or close an outline.
const GRAB_RADIUS: f32 = 10.0;

/// Smallest drawn radius of a planting, in metres, for plants of unknown spread.
const MIN_PLANTING_RADIUS: f32 = 0.25;

/// Background width suggested for a new picture, in metres.
const DEFAULT_BACKGROUND_WIDTH: f32 = 50.0;

/// How much one zoom step magnifies.
const ZOOM_STEP: f32 = 1.25;

type Loaded = (Vec<Plant>, Homestead, SiteMap);

/// Something on the map that can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Corner(i64, usize),
    Planting(i64),
}

/// Keys the map responds to while drawing or placing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKey {
    Finish,
    Cancel,
    Undo,
}

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Loaded, String>),
    BackgroundLoaded(Result<Option<Vec<u8>>, String>),
    Saved(Result<(), String>),
    // From the canvas.
    Resized(Pixels),
    Pan(Pixels),
    Zoom(f32, Pixels),
    Press(Point),
    StartDrag(Target),
    DragTo(Point),
    EndDrag,
    Key(MapKey),
    // From the toolbar and side panel.
    ZoomIn,
    ZoomOut,
    Fit,
    ShowGrid(bool),
    SnapToGrid(bool),
    SelectArea(i64),
    SelectPlanting(i64),
    DrawOutline(i64),
    FinishOutline,
    UndoCorner,
    CancelTool,
    RemoveOutline(i64),
    UseMeasuredSize(i64),
    Place(i64),
    RemoveFromMap(i64),
    ChooseBackground,
    BackgroundChosen(Result<Option<(Vec<u8>, u32, u32)>, String>),
    BackgroundWidth(String),
    RemoveBackground,
}

/// What clicking the map does.
#[derive(Clone, Debug, PartialEq)]
enum Tool {
    Select,
    /// Drawing an area's outline; the corners so far.
    Outline(i64, Vec<Point>),
    /// Placing a planting.
    Place(i64),
}

/// How the grid is shown and used.
#[derive(Clone, Copy, Debug)]
struct GridOptions {
    show: bool,
    /// Corners snap to the grid while drawing and dragging.
    snap: bool,
}

/// Whether the view keeps the whole map in sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Framing {
    /// Not fitted yet: waiting for the map and the canvas size.
    Pending,
    /// Fitted, and refitted as the canvas grows or shrinks.
    Following,
    /// The user has panned or zoomed, so the view stays put.
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selection {
    None,
    Area(i64),
    Planting(i64),
}

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct SiteMapPage {
    db: Option<Database>,
    status: Status,
    plants: Vec<Plant>,
    homestead: Homestead,
    map: SiteMap,
    background: Option<Handle>,
    background_width: String,
    choosing_background: bool,
    viewport: Viewport,
    canvas_size: Option<Pixels>,
    framing: Framing,
    grid: GridOptions,
    tool: Tool,
    selection: Selection,
    dragging: Option<Target>,
    error: Option<String>,
}

impl Default for SiteMapPage {
    fn default() -> Self {
        Self {
            db: None,
            status: Status::Loading,
            plants: Vec::new(),
            homestead: Homestead::default(),
            map: SiteMap::default(),
            background: None,
            background_width: String::new(),
            choosing_background: false,
            viewport: Viewport::default(),
            canvas_size: None,
            framing: Framing::Pending,
            grid: GridOptions {
                show: true,
                snap: true,
            },
            tool: Tool::Select,
            selection: Selection::None,
            dragging: None,
            error: None,
        }
    }
}

/// Runs a blocking database call off the UI thread.
fn run<T: Send + 'static>(
    db: Database,
    call: impl FnOnce(&Database) -> db::Result<T> + Send + 'static,
    done: impl Fn(Result<T, String>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || call(&db))
                .await
                .map_err(|why| why.to_string())?
                .map_err(|why| why.to_string())
        },
        done,
    )
}

impl SiteMapPage {
    /// Starts using the opened database and loads the map from it.
    pub fn set_database(&mut self, db: Database) -> Task<Message> {
        self.db = Some(db);
        self.reload()
    }

    /// Shows that the database couldn't be opened.
    pub fn set_database_error(&mut self, why: String) {
        self.status = Status::Failed(why);
    }

    /// Reloads plants, the homestead and the map, e.g. after they changed elsewhere.
    pub fn reload(&self) -> Task<Message> {
        match &self.db {
            Some(db) => run(
                db.clone(),
                |db| Ok((db.all_plants()?, db.homestead()?, db.site_map()?)),
                Message::Loaded,
            ),
            None => Task::none(),
        }
    }

    /// Saves a change in the background; the map already shows it.
    fn save(
        &self,
        change: impl FnOnce(&Database) -> db::Result<()> + Send + 'static,
    ) -> Task<Message> {
        match &self.db {
            Some(db) => run(db.clone(), change, Message::Saved),
            None => Task::none(),
        }
    }

    fn area(&self, id: i64) -> Option<&Area> {
        self.homestead.areas.iter().find(|area| area.id == id)
    }

    fn planting(&self, id: i64) -> Option<&Planting> {
        self.homestead.plantings.iter().find(|p| p.id == id)
    }

    fn plant(&self, id: i64) -> Option<&Plant> {
        self.plants.iter().find(|plant| plant.id == id)
    }

    /// Plantings that are planned or growing, which are the ones the map shows.
    fn current_plantings(&self) -> impl Iterator<Item = &Planting> {
        self.homestead
            .plantings
            .iter()
            .filter(|p| p.status.is_current())
    }

    /// A planting's drawn radius in metres: half its plant's spread.
    fn radius(&self, planting: &Planting) -> f32 {
        self.plant(planting.plant_id)
            .and_then(|plant| plant.spread_m)
            .map_or(MIN_PLANTING_RADIUS, |spread| {
                (spread / 2.0).max(MIN_PLANTING_RADIUS)
            })
    }

    fn size(&self) -> Pixels {
        self.canvas_size.unwrap_or(Pixels { x: 800.0, y: 600.0 })
    }

    /// Shows the whole map, and keeps doing so as the canvas is resized.
    fn fit(&mut self) {
        self.framing = Framing::Following;
        if let Some(bounds) = self.map.bounds() {
            self.viewport.fit(bounds, self.size());
        }
    }

    /// Where a corner put at `point` goes: the nearest grid point when snapping.
    fn corner_point(&self, point: Point) -> Point {
        if self.grid.snap {
            snap(point, self.viewport.grid_step())
        } else {
            point
        }
    }

    /// Where the next corner of the outline being drawn would go for a click at
    /// `point`: the first corner when the click would close the outline.
    fn next_corner(&self, point: Point) -> Option<Point> {
        let Tool::Outline(_, corners) = &self.tool else {
            return None;
        };
        match corners.first() {
            Some(first)
                if corners.len() >= 3
                    && first.distance(point) <= GRAB_RADIUS / self.viewport.scale =>
            {
                Some(*first)
            }
            _ => Some(self.corner_point(point)),
        }
    }

    /// The smallest outlined area containing `point`.
    fn area_at(&self, point: Point) -> Option<i64> {
        self.map
            .outlines
            .iter()
            .filter(|(_, outline)| contains(outline, point))
            .min_by(|(_, a), (_, b)| polygon_area(a).total_cmp(&polygon_area(b)))
            .map(|(id, _)| *id)
    }

    /// What is under a screen position: a corner of the selected area or a planting.
    fn target_at(&self, point: Point) -> Option<Target> {
        let grab = GRAB_RADIUS / self.viewport.scale;
        if let Selection::Area(area_id) = self.selection
            && let Some(outline) = self.map.outlines.get(&area_id)
            && let Some(index) = outline.iter().position(|p| p.distance(point) <= grab)
        {
            return Some(Target::Corner(area_id, index));
        }
        self.current_plantings()
            .filter_map(|planting| {
                let position = *self.map.positions.get(&planting.id)?;
                let distance = position.distance(point);
                (distance <= self.radius(planting).max(grab)).then_some((planting.id, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| Target::Planting(id))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "a flat match over the page's messages"
    )]
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(Ok((plants, homestead, map))) => {
                let had_background = self.map.background.is_some();
                self.plants = plants;
                self.homestead = homestead;
                self.map = map;
                self.status = Status::Ready;
                // Keep a drawing in progress only while its area exists.
                match &self.tool {
                    Tool::Outline(id, _) if self.area(*id).is_none() => self.tool = Tool::Select,
                    Tool::Place(id) if self.planting(*id).is_none() => self.tool = Tool::Select,
                    _ => {}
                }
                if let Some(background) = self.map.background {
                    self.background_width = site_map_width(background.width_m);
                }
                if self.framing == Framing::Pending && self.canvas_size.is_some() {
                    self.fit();
                }
                match (&self.db, self.map.background) {
                    (Some(db), Some(_)) if !had_background || self.background.is_none() => run(
                        db.clone(),
                        Database::site_map_image,
                        Message::BackgroundLoaded,
                    ),
                    (_, None) => {
                        self.background = None;
                        Task::none()
                    }
                    _ => Task::none(),
                }
            }
            Message::Loaded(Err(why)) => {
                self.status = Status::Failed(why);
                Task::none()
            }
            Message::BackgroundLoaded(Ok(image)) => {
                self.background = image.map(Handle::from_bytes);
                Task::none()
            }
            Message::BackgroundLoaded(Err(why))
            | Message::Saved(Err(why))
            | Message::BackgroundChosen(Err(why)) => {
                self.choosing_background = false;
                self.error = Some(fl!("site-map-save-error", error = why));
                Task::none()
            }
            Message::Saved(Ok(())) => Task::none(),
            Message::Resized(size) => {
                self.canvas_size = Some(size);
                let ready = matches!(self.status, Status::Ready);
                if ready && self.framing != Framing::Manual {
                    self.fit();
                }
                Task::none()
            }
            Message::Pan(by) => {
                self.framing = Framing::Manual;
                self.viewport.pan(by);
                Task::none()
            }
            Message::Zoom(factor, at) => {
                self.framing = Framing::Manual;
                self.viewport.zoom_at(factor, at, self.size());
                Task::none()
            }
            Message::ZoomIn | Message::ZoomOut => {
                let factor = if matches!(message, Message::ZoomIn) {
                    ZOOM_STEP
                } else {
                    1.0 / ZOOM_STEP
                };
                let size = self.size();
                let middle = Pixels {
                    x: size.x / 2.0,
                    y: size.y / 2.0,
                };
                self.framing = Framing::Manual;
                self.viewport.zoom_at(factor, middle, size);
                Task::none()
            }
            Message::Fit => {
                self.fit();
                Task::none()
            }
            Message::SnapToGrid(snap) => {
                self.grid.snap = snap;
                Task::none()
            }
            Message::ShowGrid(show) => {
                self.grid.show = show;
                Task::none()
            }
            Message::Press(point) => self.press(point),
            Message::StartDrag(target) => {
                self.selection = match target {
                    Target::Corner(area_id, _) => Selection::Area(area_id),
                    Target::Planting(id) => Selection::Planting(id),
                };
                self.dragging = Some(target);
                Task::none()
            }
            Message::DragTo(point) => {
                match self.dragging {
                    Some(Target::Corner(area_id, index)) => {
                        let point = self.corner_point(point);
                        if let Some(corner) = self
                            .map
                            .outlines
                            .get_mut(&area_id)
                            .and_then(|outline| outline.get_mut(index))
                        {
                            *corner = point;
                        }
                    }
                    Some(Target::Planting(id)) => {
                        self.map.positions.insert(id, point);
                    }
                    None => {}
                }
                Task::none()
            }
            Message::EndDrag => match self.dragging.take() {
                Some(Target::Corner(area_id, _)) => {
                    let outline = self.map.outlines.get(&area_id).cloned();
                    self.save(move |db| db.set_area_outline(area_id, outline.as_deref()))
                }
                Some(Target::Planting(id)) => {
                    let position = self.map.positions.get(&id).copied();
                    self.save(move |db| db.set_planting_position(id, position))
                }
                None => Task::none(),
            },
            Message::Key(MapKey::Finish) | Message::FinishOutline => self.finish_outline(),
            Message::Key(MapKey::Undo) | Message::UndoCorner => {
                if let Tool::Outline(_, corners) = &mut self.tool {
                    corners.pop();
                }
                Task::none()
            }
            Message::Key(MapKey::Cancel) | Message::CancelTool => {
                self.tool = Tool::Select;
                Task::none()
            }
            Message::SelectArea(id) => {
                self.tool = Tool::Select;
                self.selection = Selection::Area(id);
                Task::none()
            }
            Message::SelectPlanting(id) => {
                self.tool = Tool::Select;
                self.selection = Selection::Planting(id);
                Task::none()
            }
            Message::DrawOutline(id) => {
                self.selection = Selection::Area(id);
                self.tool = Tool::Outline(id, Vec::new());
                Task::none()
            }
            Message::RemoveOutline(id) => {
                self.map.outlines.remove(&id);
                self.save(move |db| db.set_area_outline(id, None))
            }
            Message::UseMeasuredSize(id) => {
                let Some(outline) = self.map.outlines.get(&id) else {
                    return Task::none();
                };
                let size = (polygon_area(outline) * 10.0).round() / 10.0;
                let Some(area) = self.homestead.areas.iter_mut().find(|a| a.id == id) else {
                    return Task::none();
                };
                area.size_m2 = Some(size);
                let area = area.clone();
                self.save(move |db| db.update_area(&area))
            }
            Message::Place(id) => {
                self.selection = Selection::Planting(id);
                self.tool = Tool::Place(id);
                Task::none()
            }
            Message::RemoveFromMap(id) => {
                self.map.positions.remove(&id);
                self.save(move |db| db.set_planting_position(id, None))
            }
            Message::ChooseBackground => {
                self.choosing_background = true;
                choose_background()
            }
            Message::BackgroundChosen(Ok(None)) => {
                self.choosing_background = false;
                Task::none()
            }
            Message::BackgroundChosen(Ok(Some((jpeg, width_px, height_px)))) => {
                self.choosing_background = false;
                let background = Background {
                    width_m: self
                        .map
                        .background
                        .map_or(DEFAULT_BACKGROUND_WIDTH, |b| b.width_m),
                    width_px,
                    height_px,
                };
                self.map.background = Some(background);
                self.background_width = site_map_width(background.width_m);
                self.background = Some(Handle::from_bytes(jpeg.clone()));
                self.fit();
                self.save(move |db| db.set_site_map_image(Some((&jpeg, background))))
            }
            Message::BackgroundWidth(text) => {
                let width = text.trim().replace(',', ".").parse::<f32>().ok();
                self.background_width = text;
                match (width, &mut self.map.background) {
                    (Some(width), Some(background)) if width.is_finite() && width > 0.0 => {
                        background.width_m = width;
                        self.save(move |db| db.set_site_map_width(width))
                    }
                    _ => Task::none(),
                }
            }
            Message::RemoveBackground => {
                self.map.background = None;
                self.background = None;
                self.save(|db| db.set_site_map_image(None))
            }
        }
    }

    /// Handles a click on an empty part of the map, according to the tool.
    fn press(&mut self, point: Point) -> Task<Message> {
        // Corners go where the preview shows them; clicking the first one closes.
        let next_corner = self.next_corner(point);
        match &mut self.tool {
            Tool::Select => {
                self.selection = self.area_at(point).map_or(Selection::None, Selection::Area);
                Task::none()
            }
            Tool::Outline(_, corners) => {
                let Some(corner) = next_corner else {
                    return Task::none();
                };
                if corners.len() >= 3 && corners.first() == Some(&corner) {
                    return self.finish_outline();
                }
                corners.push(corner);
                Task::none()
            }
            Tool::Place(id) => {
                let id = *id;
                self.map.positions.insert(id, point);
                self.tool = Tool::Select;
                self.selection = Selection::Planting(id);
                self.save(move |db| db.set_planting_position(id, Some(point)))
            }
        }
    }

    fn finish_outline(&mut self) -> Task<Message> {
        let Tool::Outline(area_id, corners) = &self.tool else {
            return Task::none();
        };
        if corners.len() < 3 {
            return Task::none();
        }
        let (area_id, corners) = (*area_id, corners.clone());
        self.map.outlines.insert(area_id, corners.clone());
        self.tool = Tool::Select;
        self.selection = Selection::Area(area_id);
        self.save(move |db| db.set_area_outline(area_id, Some(&corners)))
    }

    pub fn view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        match &self.status {
            Status::Loading => return widget::text::body(fl!("site-map-loading")).into(),
            Status::Failed(why) => {
                return widget::text::body(fl!("site-map-load-error", error = why.as_str())).into();
            }
            Status::Ready => {}
        }

        let toolbar = widget::row::with_capacity(5)
            .push(tool_button(
                "zoom-in-symbolic",
                fl!("site-map-zoom-in"),
                Message::ZoomIn,
            ))
            .push(tool_button(
                "zoom-out-symbolic",
                fl!("site-map-zoom-out"),
                Message::ZoomOut,
            ))
            .push(tool_button(
                "zoom-fit-best-symbolic",
                fl!("site-map-fit"),
                Message::Fit,
            ))
            .push(
                widget::checkbox(self.grid.show)
                    .label(fl!("site-map-grid"))
                    .on_toggle(Message::ShowGrid),
            )
            .push(
                widget::checkbox(self.grid.snap)
                    .label(fl!("site-map-snap"))
                    .on_toggle(Message::SnapToGrid),
            )
            .push(widget::space::horizontal())
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        let mut map = widget::column::with_capacity(3)
            .push(toolbar)
            .spacing(spacing.space_xs)
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(why) = &self.error {
            map = map.push(widget::text::body(why.as_str()));
        }
        map = map.push(
            canvas::Canvas::new(MapCanvas { page: self })
                .width(Length::Fill)
                .height(Length::Fill),
        );

        widget::row::with_capacity(2)
            .push(map)
            .push(
                widget::scrollable(self.panel_view())
                    .width(Length::Fixed(320.0))
                    .height(Length::Fill),
            )
            .spacing(spacing.space_m)
            .height(Length::Fill)
            .into()
    }

    fn panel_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(8).spacing(spacing.space_m);

        match &self.tool {
            Tool::Outline(area_id, corners) => {
                let name = self.area(*area_id).map_or("", |a| a.name.as_str());
                return column
                    .push(widget::text::title4(fl!("site-map-drawing", area = name)))
                    .push(widget::text::body(fl!("site-map-drawing-help")))
                    .push(widget::text::caption(fl!(
                        "site-map-corners",
                        count = corners.len()
                    )))
                    .push(
                        widget::row::with_capacity(3)
                            .spacing(spacing.space_xs)
                            .push(
                                widget::button::suggested(fl!("site-map-finish")).on_press_maybe(
                                    (corners.len() >= 3).then_some(Message::FinishOutline),
                                ),
                            )
                            .push(
                                widget::button::standard(fl!("site-map-undo")).on_press_maybe(
                                    (!corners.is_empty()).then_some(Message::UndoCorner),
                                ),
                            )
                            .push(
                                widget::button::standard(fl!("cancel"))
                                    .on_press(Message::CancelTool),
                            ),
                    )
                    .into();
            }
            Tool::Place(id) => {
                let label = self
                    .planting(*id)
                    .map_or_else(String::new, |p| planting_label(p, &self.plants));
                return column
                    .push(widget::text::title4(fl!(
                        "site-map-placing",
                        planting = label
                    )))
                    .push(widget::text::body(fl!("site-map-placing-help")))
                    .push(widget::button::standard(fl!("cancel")).on_press(Message::CancelTool))
                    .into();
            }
            Tool::Select => {}
        }

        match self.selection {
            Selection::Area(id) => {
                if let Some(area) = self.area(id) {
                    column = column.push(self.area_panel(area));
                }
            }
            Selection::Planting(id) => {
                if let Some(planting) = self.planting(id) {
                    column = column.push(self.planting_panel(planting));
                }
            }
            Selection::None => {
                if self.map.outlines.is_empty() && self.map.positions.is_empty() {
                    column = column.push(widget::text::body(fl!("site-map-start")));
                }
            }
        }

        column
            .push(self.areas_list())
            .push(self.background_panel())
            .into()
    }

    fn area_panel<'a>(&'a self, area: &'a Area) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(8)
            .spacing(spacing.space_s)
            .push(widget::text::title4(area.name.as_str()))
            .push(widget::text::caption(area.kind.label()));

        let mut actions = widget::row::with_capacity(2).spacing(spacing.space_xs);
        if let Some(outline) = self.map.outlines.get(&area.id) {
            let measured = polygon_area(outline);
            column = column.push(widget::text::body(fl!(
                "site-map-measured",
                size = format_m2(measured)
            )));
            let differs = area
                .size_m2
                .is_none_or(|size| (size - measured).abs() >= 0.1);
            if differs {
                if let Some(size) = area.size_m2 {
                    column = column.push(widget::text::caption(fl!(
                        "site-map-recorded",
                        size = format_m2(size)
                    )));
                }
                column = column.push(
                    widget::button::standard(fl!("site-map-use-measured"))
                        .on_press(Message::UseMeasuredSize(area.id)),
                );
            }
            column = column.push(widget::text::caption(fl!("site-map-corner-help")));
            actions = actions
                .push(
                    widget::button::standard(fl!("site-map-redraw"))
                        .on_press(Message::DrawOutline(area.id)),
                )
                .push(
                    widget::button::destructive(fl!("site-map-remove-outline"))
                        .on_press(Message::RemoveOutline(area.id)),
                );
        } else {
            column = column.push(widget::text::body(fl!("site-map-no-outline")));
            actions = actions.push(
                widget::button::suggested(fl!("site-map-draw"))
                    .on_press(Message::DrawOutline(area.id)),
            );
        }
        column = column.push(actions);

        let plantings: Vec<&Planting> = self
            .current_plantings()
            .filter(|p| p.area_id == area.id)
            .collect();
        if !plantings.is_empty() {
            let list = plantings
                .into_iter()
                .fold(widget::list_column(), |list, planting| {
                    let placed = self.map.positions.contains_key(&planting.id);
                    let action: Element<_> = if placed {
                        widget::button::text(fl!("site-map-show"))
                            .on_press(Message::SelectPlanting(planting.id))
                            .into()
                    } else {
                        widget::button::standard(fl!("site-map-place"))
                            .on_press(Message::Place(planting.id))
                            .into()
                    };
                    list.add(
                        widget::row::with_capacity(2)
                            .push(
                                widget::text::body(planting_label(planting, &self.plants))
                                    .width(Length::Fill),
                            )
                            .push(action)
                            .align_y(Alignment::Center),
                    )
                });
            column = column
                .push(widget::text::heading(fl!("site-map-plantings")))
                .push(list);
        }
        column.into()
    }

    fn planting_panel<'a>(&'a self, planting: &'a Planting) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(6)
            .spacing(spacing.space_s)
            .push(widget::text::title4(planting_label(planting, &self.plants)));
        if let Some(area) = self.area(planting.area_id) {
            column = column.push(
                widget::button::link(area.name.clone()).on_press(Message::SelectArea(area.id)),
            );
        }
        if let Some(spread) = self.plant(planting.plant_id).and_then(|p| p.spread_m) {
            column = column.push(widget::text::caption(fl!(
                "site-map-spread",
                spread = site_map_width(spread)
            )));
        }
        let mut actions = widget::row::with_capacity(2).spacing(spacing.space_xs);
        if self.map.positions.contains_key(&planting.id) {
            column = column.push(widget::text::caption(fl!("site-map-drag-help")));
            actions = actions
                .push(
                    widget::button::standard(fl!("site-map-move"))
                        .on_press(Message::Place(planting.id)),
                )
                .push(
                    widget::button::destructive(fl!("site-map-remove-planting"))
                        .on_press(Message::RemoveFromMap(planting.id)),
                );
        } else {
            actions = actions.push(
                widget::button::suggested(fl!("site-map-place"))
                    .on_press(Message::Place(planting.id)),
            );
        }
        column.push(actions).into()
    }

    fn areas_list(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(2)
            .spacing(spacing.space_s)
            .push(widget::text::heading(fl!("site-map-areas")));
        if self.homestead.areas.is_empty() {
            return column
                .push(widget::text::caption(fl!("site-map-no-areas")))
                .into();
        }
        let list = self
            .homestead
            .areas
            .iter()
            .fold(widget::list_column(), |list, area| {
                let status = if self.map.outlines.contains_key(&area.id) {
                    fl!("site-map-on-map")
                } else {
                    fl!("site-map-not-on-map")
                };
                list.add(
                    widget::button::custom(
                        widget::column::with_capacity(2)
                            .push(widget::text::body(area.name.as_str()))
                            .push(widget::text::caption(status))
                            .width(Length::Fill),
                    )
                    .class(cosmic::theme::Button::Text)
                    .selected(self.selection == Selection::Area(area.id))
                    .on_press(Message::SelectArea(area.id))
                    .width(Length::Fill),
                )
            });
        column = column.push(list);
        column.into()
    }

    fn background_panel(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(4)
            .spacing(spacing.space_s)
            .push(widget::text::heading(fl!("site-map-background")));
        let choose = widget::button::standard(if self.map.background.is_some() {
            fl!("site-map-background-change")
        } else {
            fl!("site-map-background-add")
        })
        .on_press_maybe((!self.choosing_background).then_some(Message::ChooseBackground));

        if self.map.background.is_some() {
            column = column
                .push(field(
                    fl!("site-map-background-width"),
                    widget::text_input("", &self.background_width)
                        .on_input(Message::BackgroundWidth)
                        .width(Length::Fixed(120.0)),
                ))
                .push(
                    widget::row::with_capacity(2)
                        .spacing(spacing.space_xs)
                        .push(choose)
                        .push(
                            widget::button::destructive(fl!("site-map-background-remove"))
                                .on_press(Message::RemoveBackground),
                        ),
                );
        } else {
            column = column
                .push(widget::text::caption(fl!("site-map-background-help")))
                .push(choose);
        }
        column.into()
    }
}

fn tool_button(name: &'static str, label: String, message: Message) -> Element<'static, Message> {
    tooltip(
        widget::button::icon(icon::from_name(name)).on_press(message),
        widget::text::body(label),
        tooltip::Position::Bottom,
    )
    .into()
}

/// A length in metres without needless decimals.
fn site_map_width(metres: f32) -> String {
    crate::journal::format_amount(f64::from(metres))
}

fn format_m2(size: f32) -> String {
    crate::journal::format_amount(f64::from((size * 10.0).round() / 10.0))
}

/// The fill colour of an area of each kind.
fn kind_color(kind: AreaKind) -> Color {
    let (r, g, b) = match kind {
        AreaKind::Bed => (0.55, 0.72, 0.30),
        AreaKind::Orchard => (0.38, 0.62, 0.28),
        AreaKind::FoodForest => (0.20, 0.50, 0.25),
        AreaKind::Greenhouse => (0.55, 0.78, 0.88),
        AreaKind::Containers => (0.80, 0.58, 0.38),
        AreaKind::Hedgerow => (0.42, 0.55, 0.22),
        AreaKind::Pasture => (0.75, 0.80, 0.42),
        AreaKind::Other => (0.60, 0.60, 0.60),
    };
    Color::from_rgb(r, g, b)
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

/// Asks for a background picture and prepares it.
fn choose_background() -> Task<Message> {
    Task::perform(
        async {
            let dialog = file_chooser::open::Dialog::new()
                .title(fl!("site-map-background-choose"))
                .filter(
                    file_chooser::FileFilter::new(&fl!("editor-image-filter")).mimetype("image/*"),
                );
            let path = match dialog.open_file().await {
                Ok(response) => response
                    .url()
                    .to_file_path()
                    .map_err(|()| fl!("editor-image-not-local"))?,
                Err(file_chooser::Error::Cancelled) => return Ok(None),
                Err(why) => return Err(why.to_string()),
            };
            tokio::task::spawn_blocking(move || photo::load_plan(&path).map(Some))
                .await
                .map_err(|why| why.to_string())?
        },
        Message::BackgroundChosen,
    )
}

/// The map drawing and its mouse handling.
struct MapCanvas<'a> {
    page: &'a SiteMapPage,
}

/// What the mouse is doing on the canvas.
#[derive(Default)]
pub struct CanvasState {
    /// Panning, from this screen position.
    panning: Option<cosmic::iced::Point>,
    /// Dragging a corner or planting.
    dragging: bool,
}

fn pixels(point: cosmic::iced::Point) -> Pixels {
    Pixels {
        x: point.x,
        y: point.y,
    }
}

impl MapCanvas<'_> {
    fn size(bounds: Rectangle) -> Pixels {
        Pixels {
            x: bounds.width,
            y: bounds.height,
        }
    }

    fn to_screen(&self, point: Point, bounds: Rectangle) -> cosmic::iced::Point {
        let screen = self.page.viewport.to_screen(point, Self::size(bounds));
        cosmic::iced::Point::new(screen.x, screen.y)
    }

    fn to_map(&self, screen: cosmic::iced::Point, bounds: Rectangle) -> Point {
        self.page
            .viewport
            .to_map(pixels(screen), Self::size(bounds))
    }
}

impl canvas::Program<Message, cosmic::Theme, cosmic::Renderer> for MapCanvas<'_> {
    type State = CanvasState;

    fn update(
        &self,
        state: &mut CanvasState,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let size = Self::size(bounds);
        if self.page.canvas_size != Some(size) {
            return Some(canvas::Action::publish(Message::Resized(size)));
        }
        let page = self.page;

        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(last) = state.panning {
                    let position = cursor.position()?;
                    state.panning = Some(position);
                    return Some(canvas::Action::publish(Message::Pan(Pixels {
                        x: position.x - last.x,
                        y: position.y - last.y,
                    })));
                }
                if state.dragging {
                    let position = cursor.position_in(bounds)?;
                    return Some(canvas::Action::publish(Message::DragTo(
                        self.to_map(position, bounds),
                    )));
                }
                if !matches!(page.tool, Tool::Select) && cursor.is_over(bounds) {
                    return Some(canvas::Action::request_redraw());
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let position = cursor.position_in(bounds)?;
                match button {
                    mouse::Button::Left => {
                        let point = self.to_map(position, bounds);
                        if matches!(page.tool, Tool::Select) {
                            if let Some(target) = page.target_at(point) {
                                state.dragging = true;
                                return Some(
                                    canvas::Action::publish(Message::StartDrag(target))
                                        .and_capture(),
                                );
                            }
                            // Dragging empty ground pans the map.
                            state.panning = cursor.position();
                        }
                        Some(canvas::Action::publish(Message::Press(point)).and_capture())
                    }
                    mouse::Button::Middle | mouse::Button::Right => {
                        state.panning = cursor.position();
                        Some(canvas::Action::capture())
                    }
                    _ => None,
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                state.panning = None;
                if state.dragging {
                    state.dragging = false;
                    return Some(canvas::Action::publish(Message::EndDrag));
                }
                None
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let position = cursor.position_in(bounds)?;
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 50.0,
                };
                Some(
                    canvas::Action::publish(Message::Zoom(ZOOM_STEP.powf(lines), pixels(position)))
                        .and_capture(),
                )
            }
            canvas::Event::Keyboard(keyboard::Event::KeyPressed { key, .. })
                if !matches!(page.tool, Tool::Select) =>
            {
                let key = match key {
                    keyboard::Key::Named(keyboard::key::Named::Enter) => MapKey::Finish,
                    keyboard::Key::Named(keyboard::key::Named::Escape) => MapKey::Cancel,
                    keyboard::Key::Named(keyboard::key::Named::Backspace) => MapKey::Undo,
                    _ => return None,
                };
                Some(canvas::Action::publish(Message::Key(key)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &CanvasState,
        renderer: &cosmic::Renderer,
        theme: &cosmic::Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry<cosmic::Renderer>> {
        let page = self.page;
        let cosmic = theme.cosmic();
        let ink: Color = cosmic.on_bg_color().into();
        let accent: Color = cosmic.accent_color().into();
        let mut frame = Frame::new(renderer, bounds.size());

        frame.fill_rectangle(
            cosmic::iced::Point::ORIGIN,
            bounds.size(),
            Color::from(cosmic.primary_container_color()),
        );

        // Background picture.
        if let (Some(background), Some(handle)) = (page.map.background, &page.background) {
            let top_left = self.to_screen(Point::new(0.0, 0.0), bounds);
            let bottom_right = self.to_screen(
                Point::new(background.width_m, background.height_m()),
                bounds,
            );
            frame.draw_image(
                Rectangle::new(
                    top_left,
                    Size::new(bottom_right.x - top_left.x, bottom_right.y - top_left.y),
                ),
                canvas::Image::new(handle.clone()).opacity(0.85_f32),
            );
        }

        if page.grid.show {
            self.draw_grid(&mut frame, bounds, with_alpha(ink, 0.08));
        }

        self.draw_areas(&mut frame, bounds, ink, accent);
        self.draw_plantings(&mut frame, bounds, ink, accent);

        // Corner handles of the selected area.
        if let (Tool::Select, Selection::Area(id)) = (&page.tool, page.selection)
            && let Some(outline) = page.map.outlines.get(&id)
        {
            for corner in outline {
                let center = self.to_screen(*corner, bounds);
                let handle = Path::rectangle(
                    cosmic::iced::Point::new(center.x - 4.0, center.y - 4.0),
                    Size::new(8.0, 8.0),
                );
                frame.fill(&handle, accent);
            }
        }

        // An outline being drawn, and where the next corner would go.
        if let Tool::Outline(_, corners) = &page.tool {
            let path = self.polygon(corners, bounds, false);
            frame.stroke(&path, Stroke::default().with_color(accent).with_width(2.0));
            let next = cursor
                .position_in(bounds)
                .and_then(|position| page.next_corner(self.to_map(position, bounds)))
                .map(|corner| self.to_screen(corner, bounds));
            if let Some(next) = next {
                frame.stroke(
                    &Path::circle(next, 7.0),
                    Stroke::default().with_color(accent).with_width(1.5),
                );
            }
            if let Some(next) = next
                && let Some(last) = corners.last()
            {
                frame.stroke(
                    &Path::line(self.to_screen(*last, bounds), next),
                    Stroke {
                        line_dash: stroke::LineDash {
                            segments: &[5.0, 4.0],
                            offset: 0,
                        },
                        ..Stroke::default().with_color(accent).with_width(1.5)
                    },
                );
            }
            for (i, corner) in corners.iter().enumerate() {
                let radius = if i == 0 { 6.0 } else { 4.0 };
                frame.fill(
                    &Path::circle(self.to_screen(*corner, bounds), radius),
                    accent,
                );
            }
        }

        self.draw_scale(&mut frame, bounds, ink);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &CanvasState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.dragging || state.panning.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let Some(position) = cursor.position_in(bounds) else {
            return mouse::Interaction::default();
        };
        match self.page.tool {
            Tool::Outline(..) | Tool::Place(_) => mouse::Interaction::Crosshair,
            Tool::Select => {
                if self.page.target_at(self.to_map(position, bounds)).is_some() {
                    mouse::Interaction::Pointer
                } else {
                    mouse::Interaction::Grab
                }
            }
        }
    }
}

impl MapCanvas<'_> {
    /// Fills and outlines each area that has an outline, with its name.
    fn draw_areas(
        &self,
        frame: &mut Frame<cosmic::Renderer>,
        bounds: Rectangle,
        ink: Color,
        accent: Color,
    ) {
        let page = self.page;
        for area in &page.homestead.areas {
            let Some(outline) = page.map.outlines.get(&area.id) else {
                continue;
            };
            let selected = page.selection == Selection::Area(area.id);
            let path = self.polygon(outline, bounds, true);
            let color = kind_color(area.kind);
            frame.fill(&path, with_alpha(color, if selected { 0.45 } else { 0.3 }));
            frame.stroke(
                &path,
                Stroke::default()
                    .with_color(if selected { accent } else { color })
                    .with_width(if selected { 3.0 } else { 1.5 }),
            );
            frame.fill_text(Text {
                content: area.name.clone(),
                position: self.to_screen(label_point(outline), bounds),
                color: ink,
                size: 14.0.into(),
                align_x: cosmic::iced::widget::text::Alignment::Center,
                align_y: alignment::Vertical::Center,
                ..Text::default()
            });
        }
    }

    /// Draws each placed planting as a circle as wide as its mature spread.
    fn draw_plantings(
        &self,
        frame: &mut Frame<cosmic::Renderer>,
        bounds: Rectangle,
        ink: Color,
        accent: Color,
    ) {
        let page = self.page;
        for planting in page.current_plantings() {
            let Some(position) = page.map.positions.get(&planting.id) else {
                continue;
            };
            let center = self.to_screen(*position, bounds);
            let radius = (page.radius(planting) * page.viewport.scale).max(4.0);
            let selected = page.selection == Selection::Planting(planting.id);
            let circle = Path::circle(center, radius);
            let green = Color::from_rgb(0.18, 0.55, 0.22);
            frame.fill(
                &circle,
                if selected {
                    with_alpha(accent, 0.45)
                } else {
                    with_alpha(green, 0.35)
                },
            );
            let dash: &[f32] = if planting.status == PlantingStatus::Planned {
                &[4.0, 3.0]
            } else {
                &[]
            };
            frame.stroke(
                &circle,
                Stroke {
                    line_dash: stroke::LineDash {
                        segments: dash,
                        offset: 0,
                    },
                    ..Stroke::default()
                        .with_color(if selected { accent } else { green })
                        .with_width(if selected { 2.5 } else { 1.5 })
                },
            );
            if radius >= 18.0 || selected {
                frame.fill_text(Text {
                    content: planting_label(planting, &page.plants),
                    position: center,
                    color: ink,
                    size: 12.0.into(),
                    align_x: cosmic::iced::widget::text::Alignment::Center,
                    align_y: alignment::Vertical::Center,
                    ..Text::default()
                });
            }
        }
    }

    fn polygon(&self, points: &[Point], bounds: Rectangle, close: bool) -> Path {
        Path::new(|builder| {
            let mut points = points.iter().map(|p| self.to_screen(*p, bounds));
            if let Some(first) = points.next() {
                builder.move_to(first);
                for point in points {
                    builder.line_to(point);
                }
                if close {
                    builder.close();
                }
            }
        })
    }

    /// Faint lines every round number of metres, about 40 pixels apart.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "grid line counts are small"
    )]
    fn draw_grid(&self, frame: &mut Frame<cosmic::Renderer>, bounds: Rectangle, color: Color) {
        let step = self.page.viewport.grid_step();
        let top_left = self.to_map(cosmic::iced::Point::ORIGIN, bounds);
        let bottom_right = self.to_map(
            cosmic::iced::Point::new(bounds.width, bounds.height),
            bounds,
        );
        let stroke = Stroke::default().with_color(color).with_width(1.0);

        let first = (top_left.x / step).floor() as i64;
        let last = (bottom_right.x / step).ceil() as i64;
        for i in first..=last {
            #[expect(clippy::cast_precision_loss, reason = "grid indices are small")]
            let x = self.to_screen(Point::new(i as f32 * step, 0.0), bounds).x;
            frame.stroke(
                &Path::line(
                    cosmic::iced::Point::new(x, 0.0),
                    cosmic::iced::Point::new(x, bounds.height),
                ),
                stroke,
            );
        }
        let first = (top_left.y / step).floor() as i64;
        let last = (bottom_right.y / step).ceil() as i64;
        for i in first..=last {
            #[expect(clippy::cast_precision_loss, reason = "grid indices are small")]
            let y = self.to_screen(Point::new(0.0, i as f32 * step), bounds).y;
            frame.stroke(
                &Path::line(
                    cosmic::iced::Point::new(0.0, y),
                    cosmic::iced::Point::new(bounds.width, y),
                ),
                stroke,
            );
        }
    }

    /// A scale bar in the bottom left corner and a north arrow in the top right.
    fn draw_scale(&self, frame: &mut Frame<cosmic::Renderer>, bounds: Rectangle, ink: Color) {
        let scale = self.page.viewport.scale;
        let length = nice_length(100.0 / scale);
        let width = length * scale;
        let left = 16.0;
        let y = bounds.height - 20.0;
        let stroke = Stroke::default().with_color(ink).with_width(2.0);
        frame.stroke(
            &Path::new(|b| {
                b.move_to(cosmic::iced::Point::new(left, y - 5.0));
                b.line_to(cosmic::iced::Point::new(left, y));
                b.line_to(cosmic::iced::Point::new(left + width, y));
                b.line_to(cosmic::iced::Point::new(left + width, y - 5.0));
            }),
            stroke,
        );
        frame.fill_text(Text {
            content: fl!("site-map-metres", length = site_map_width(length)),
            position: cosmic::iced::Point::new(left + width / 2.0, y - 8.0),
            color: ink,
            size: 12.0.into(),
            align_x: cosmic::iced::widget::text::Alignment::Center,
            align_y: alignment::Vertical::Bottom,
            ..Text::default()
        });

        let x = bounds.width - 24.0;
        frame.stroke(
            &Path::new(|b| {
                b.move_to(cosmic::iced::Point::new(x, 44.0));
                b.line_to(cosmic::iced::Point::new(x, 22.0));
                b.move_to(cosmic::iced::Point::new(x - 5.0, 28.0));
                b.line_to(cosmic::iced::Point::new(x, 22.0));
                b.line_to(cosmic::iced::Point::new(x + 5.0, 28.0));
            }),
            stroke,
        );
        frame.fill_text(Text {
            content: fl!("site-map-north"),
            position: cosmic::iced::Point::new(x, 20.0),
            color: ink,
            size: 12.0.into(),
            align_x: cosmic::iced::widget::text::Alignment::Center,
            align_y: alignment::Vertical::Bottom,
            ..Text::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::homestead::Area;

    fn page() -> SiteMapPage {
        let mut page = SiteMapPage::default();
        page.homestead.areas = vec![
            Area {
                id: 1,
                ..Area::new("Bed".into())
            },
            Area {
                id: 2,
                ..Area::new("Orchard".into())
            },
        ];
        page.homestead.plantings = vec![Planting {
            id: 10,
            ..Planting::new(1, 100)
        }];
        page.status = Status::Ready;
        page
    }

    #[test]
    fn drawing_an_outline_closes_on_the_first_corner() {
        let mut page = page();
        page.grid.snap = false;
        let _ = page.update(Message::DrawOutline(1));
        for (x, y) in [(0.0, 0.0), (4.0, 0.0), (4.0, 2.0)] {
            let _ = page.update(Message::Press(Point::new(x, y)));
        }
        let _ = page.update(Message::UndoCorner);
        let _ = page.update(Message::Press(Point::new(4.0, 3.0)));
        // Clicking near the first corner closes the outline.
        let _ = page.update(Message::Press(Point::new(0.1, 0.1)));
        assert_eq!(page.tool, Tool::Select);
        assert_eq!(page.selection, Selection::Area(1));
        let outline = &page.map.outlines[&1];
        assert_eq!(outline.len(), 3);
        assert!((polygon_area(outline) - 6.0).abs() < 1e-4);
    }

    #[test]
    fn corners_snap_to_the_grid() {
        let mut page = page();
        // At the default zoom the grid is 2 m.
        let _ = page.update(Message::DrawOutline(1));
        for (x, y) in [(0.3, -0.4), (5.2, 0.6), (4.9, 3.2)] {
            let _ = page.update(Message::Press(Point::new(x, y)));
        }
        let Tool::Outline(_, corners) = &page.tool else {
            panic!("still drawing");
        };
        assert_eq!(
            corners,
            &vec![
                Point::new(0.0, 0.0),
                Point::new(6.0, 0.0),
                Point::new(4.0, 4.0)
            ]
        );
        let _ = page.update(Message::FinishOutline);

        // Dragged corners snap too, but plantings don't.
        let _ = page.update(Message::StartDrag(Target::Corner(1, 1)));
        let _ = page.update(Message::DragTo(Point::new(7.1, 1.2)));
        let _ = page.update(Message::EndDrag);
        assert_eq!(page.map.outlines[&1][1], Point::new(8.0, 2.0));

        let _ = page.update(Message::Place(10));
        let _ = page.update(Message::Press(Point::new(2.3, 2.3)));
        assert_eq!(page.map.positions[&10], Point::new(2.3, 2.3));

        // Without snapping, corners go where clicked.
        let _ = page.update(Message::SnapToGrid(false));
        let _ = page.update(Message::DrawOutline(2));
        let _ = page.update(Message::Press(Point::new(0.3, -0.4)));
        assert_eq!(
            page.next_corner(Point::new(1.1, 1.1)),
            Some(Point::new(1.1, 1.1))
        );
        let Tool::Outline(_, corners) = &page.tool else {
            panic!("still drawing");
        };
        assert_eq!(corners, &vec![Point::new(0.3, -0.4)]);
    }

    #[test]
    fn the_view_follows_the_window_until_moved() {
        let mut page = page();
        page.map.outlines.insert(
            1,
            vec![
                Point::new(0.0, 0.0),
                Point::new(40.0, 0.0),
                Point::new(40.0, 20.0),
            ],
        );
        let _ = page.update(Message::Resized(Pixels { x: 400.0, y: 400.0 }));
        let small = page.viewport.scale;

        // A bigger window, such as going fullscreen, shows the map bigger.
        let _ = page.update(Message::Resized(Pixels {
            x: 1600.0,
            y: 1000.0,
        }));
        assert!(page.viewport.scale > small * 3.0);

        // Once the user zooms, resizing leaves the view alone...
        let _ = page.update(Message::ZoomIn);
        let zoomed = page.viewport.scale;
        let _ = page.update(Message::Resized(Pixels { x: 800.0, y: 600.0 }));
        assert!((page.viewport.scale - zoomed).abs() < 1e-4);

        // ...until they ask to see everything again: 800 px for 40 m, less the margin.
        let _ = page.update(Message::Fit);
        assert!((page.viewport.scale - 18.0).abs() < 1e-4);
        let _ = page.update(Message::Resized(Pixels {
            x: 1600.0,
            y: 1000.0,
        }));
        assert!((page.viewport.scale - 36.0).abs() < 1e-4);
    }

    #[test]
    fn outlines_need_three_corners() {
        let mut page = page();
        let _ = page.update(Message::DrawOutline(1));
        let _ = page.update(Message::Press(Point::new(0.0, 0.0)));
        let _ = page.update(Message::Press(Point::new(1.0, 0.0)));
        let _ = page.update(Message::FinishOutline);
        assert!(page.map.outlines.is_empty());
        let _ = page.update(Message::Key(MapKey::Cancel));
        assert_eq!(page.tool, Tool::Select);
    }

    #[test]
    fn plantings_are_placed_then_dragged() {
        let mut page = page();
        let _ = page.update(Message::Place(10));
        let _ = page.update(Message::Press(Point::new(2.0, 2.0)));
        assert_eq!(page.map.positions.get(&10), Some(&Point::new(2.0, 2.0)));
        assert_eq!(page.tool, Tool::Select);

        assert_eq!(
            page.target_at(Point::new(2.1, 2.0)),
            Some(Target::Planting(10))
        );
        let _ = page.update(Message::StartDrag(Target::Planting(10)));
        let _ = page.update(Message::DragTo(Point::new(3.0, 1.0)));
        let _ = page.update(Message::EndDrag);
        assert_eq!(page.map.positions.get(&10), Some(&Point::new(3.0, 1.0)));
        assert_eq!(page.dragging, None);
    }

    #[test]
    fn clicking_selects_the_smallest_area_underneath() {
        let mut page = page();
        let square = |size: f32| {
            vec![
                Point::new(0.0, 0.0),
                Point::new(size, 0.0),
                Point::new(size, size),
                Point::new(0.0, size),
            ]
        };
        page.map.outlines.insert(2, square(20.0));
        page.map.outlines.insert(1, square(5.0));
        let _ = page.update(Message::Press(Point::new(1.0, 1.0)));
        assert_eq!(page.selection, Selection::Area(1));
        let _ = page.update(Message::Press(Point::new(10.0, 10.0)));
        assert_eq!(page.selection, Selection::Area(2));
        let _ = page.update(Message::Press(Point::new(30.0, 30.0)));
        assert_eq!(page.selection, Selection::None);

        // With an area selected, its corners can be grabbed.
        let _ = page.update(Message::SelectArea(1));
        assert_eq!(
            page.target_at(Point::new(5.1, 5.0)),
            Some(Target::Corner(1, 2))
        );
    }

    #[test]
    fn measured_sizes_update_the_area() {
        let mut page = page();
        page.map.outlines.insert(
            1,
            vec![
                Point::new(0.0, 0.0),
                Point::new(3.0, 0.0),
                Point::new(3.0, 2.04),
            ],
        );
        let _ = page.update(Message::UseMeasuredSize(1));
        assert_eq!(page.area(1).and_then(|a| a.size_m2), Some(3.1));
    }
}
