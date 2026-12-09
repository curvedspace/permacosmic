// SPDX-License-Identifier: MPL-2.0

use crate::config::Config;
use crate::db::Database;
use crate::fl;
use crate::pages::guilds::{self, GuildsPage};
use crate::pages::homestead::{self, HomesteadPage};
use crate::pages::plants::{self, PlantsPage};
use cosmic::cosmic_config::{self, CosmicConfigEntry};
use cosmic::iced::alignment::Horizontal;
use cosmic::iced::{Length, Subscription};
use cosmic::prelude::*;
use cosmic::widget::{self, about::About, icon, menu, nav_bar};
use std::collections::HashMap;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const APP_ICON: &[u8] = include_bytes!("../resources/icons/hicolor/scalable/apps/icon.svg");

/// The application model stores app-specific state used to describe its interface and
/// drive its logic.
pub struct AppModel {
    /// Application state which is managed by the COSMIC runtime.
    core: cosmic::Core,
    /// Display a context drawer with the designated page if defined.
    context_page: ContextPage,
    /// The about page for this app.
    about: About,
    /// Contains items assigned to the nav bar panel.
    nav: nav_bar::Model,
    /// Key bindings for the application's menu bar.
    key_binds: HashMap<menu::KeyBind, MenuAction>,
    /// Configuration data that persists between application runs.
    config: Config,
    /// The plant database page.
    plants: PlantsPage,
    /// The guilds page.
    guilds: GuildsPage,
    /// The homestead page.
    homestead: HomesteadPage,
}

/// Messages emitted by the application and its widgets.
#[derive(Debug, Clone)]
pub enum Message {
    DatabaseOpened(Result<Database, String>),
    Guilds(guilds::Message),
    Homestead(homestead::Message),
    LaunchUrl(String),
    Plants(plants::Message),
    /// Switch to the plants page, then handle the message there.
    OnPlantsPage(plants::Message),
    ToggleContextPage(ContextPage),
    UpdateConfig(Config),
}

/// Create a COSMIC application from the app model
impl cosmic::Application for AppModel {
    /// The async executor that will be used to run your application's commands.
    type Executor = cosmic::executor::Default;

    /// Data that your application receives to its init method.
    type Flags = ();

    /// Messages which the application and its widgets will emit.
    type Message = Message;

    /// Unique identifier in RDNN (reverse domain name notation) format.
    const APP_ID: &'static str = "io.github.curvedspace.Permacosmic";

    fn core(&self) -> &cosmic::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut cosmic::Core {
        &mut self.core
    }

    /// Initializes the application with any given flags and startup commands.
    fn init(
        core: cosmic::Core,
        _flags: Self::Flags,
    ) -> (Self, Task<cosmic::Action<Self::Message>>) {
        let mut nav = nav_bar::Model::default();

        nav.insert()
            .text(fl!("plants"))
            .data::<Page>(Page::Plants)
            .icon(icon::from_name("emoji-nature-symbolic"))
            .activate();

        nav.insert()
            .text(fl!("guilds"))
            .data::<Page>(Page::Guilds)
            .icon(icon::from_name("view-grid-symbolic"));

        nav.insert()
            .text(fl!("homestead"))
            .data::<Page>(Page::Homestead)
            .icon(icon::from_name("go-home-symbolic"));

        // Create the about widget
        let about = About::default()
            .name(fl!("app-title"))
            .icon(widget::icon::from_svg_bytes(APP_ICON))
            .version(env!("CARGO_PKG_VERSION"))
            .links([(fl!("repository"), REPOSITORY)])
            .license(env!("CARGO_PKG_LICENSE"));

        // Construct the app model with the runtime's core.
        let mut app = AppModel {
            core,
            context_page: ContextPage::default(),
            about,
            nav,
            key_binds: HashMap::new(),
            // Optional configuration file for an application.
            config: cosmic_config::Config::new(Self::APP_ID, Config::VERSION).map_or_else(
                |why| {
                    eprintln!("error opening app config: {why}");
                    Config::default()
                },
                |context| match Config::get_entry(&context) {
                    Ok(config) => config,
                    Err((errors, config)) => {
                        for why in errors {
                            eprintln!("error loading app config: {why}");
                        }

                        config
                    }
                },
            ),
            plants: PlantsPage::default(),
            guilds: GuildsPage::default(),
            homestead: HomesteadPage::default(),
        };

        // Open the database in the background, then set the window title.
        let open_db = cosmic::task::future(async {
            let opened = tokio::task::spawn_blocking(|| {
                Database::default_path(Self::APP_ID).and_then(|path| Database::open(&path))
            })
            .await;
            Message::DatabaseOpened(match opened {
                Ok(result) => result.map_err(|why| why.to_string()),
                Err(why) => Err(why.to_string()),
            })
        });

        let command = app.update_title();

        (app, Task::batch([open_db, command]))
    }

    /// Elements to pack at the start of the header bar.
    fn header_start(&self) -> Vec<Element<'_, Self::Message>> {
        let menu_bar = menu::bar(vec![
            menu::Tree::with_children(
                menu::root(fl!("plants")).apply(Element::from),
                menu::items(
                    &self.key_binds,
                    vec![
                        menu::Item::Button(fl!("plant-add"), None, MenuAction::AddPlant),
                        menu::Item::Divider,
                        menu::Item::Button(
                            fl!("plants-restore-hidden"),
                            None,
                            MenuAction::RestoreHiddenPlants,
                        ),
                    ],
                ),
            ),
            menu::Tree::with_children(
                menu::root(fl!("view")).apply(Element::from),
                menu::items(
                    &self.key_binds,
                    vec![menu::Item::Button(fl!("about"), None, MenuAction::About)],
                ),
            ),
        ]);

        vec![menu_bar.into()]
    }

    /// Enables the COSMIC application to create a nav bar with this model.
    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }

    /// Display a context drawer if the context page is requested.
    fn context_drawer(&self) -> widget::ContextDrawer<'_, Self::Message> {
        match self.context_page {
            ContextPage::About => widget::context_drawer(
                widget::about(&self.about, |url| Message::LaunchUrl(url.to_string())),
                Message::ToggleContextPage(ContextPage::About),
            ),
            ContextPage::Plant => {
                let drawer = widget::context_drawer(
                    self.plants.drawer_view().map(Message::Plants),
                    Message::ToggleContextPage(ContextPage::Plant),
                )
                .title(self.plants.drawer_title());
                match self.plants.drawer_footer() {
                    Some(footer) => drawer.footer(footer.map(Message::Plants)),
                    None => drawer,
                }
            }
            ContextPage::Planting => {
                let drawer = widget::context_drawer(
                    self.homestead.drawer_view().map(Message::Homestead),
                    Message::ToggleContextPage(ContextPage::Planting),
                )
                .title(self.homestead.drawer_title());
                match self.homestead.drawer_footer() {
                    Some(footer) => drawer.footer(footer.map(Message::Homestead)),
                    None => drawer,
                }
            }
        }
    }

    /// Display a modal dialog when one is requested.
    fn dialog(&self) -> Option<Element<'_, Self::Message>> {
        match self.nav.active_data::<Page>() {
            Some(Page::Plants) | None => self.plants.dialog().map(|d| d.map(Message::Plants)),
            Some(Page::Guilds) => self.guilds.dialog().map(|d| d.map(Message::Guilds)),
            Some(Page::Homestead) => self.homestead.dialog().map(|d| d.map(Message::Homestead)),
        }
    }

    /// Describes the interface based on the current state of the application model.
    fn view(&self) -> Element<'_, Self::Message> {
        let content: Element<_> = match self.nav.active_data::<Page>() {
            Some(Page::Plants) | None => self.plants.view().map(Message::Plants),
            Some(Page::Guilds) => self.guilds.view().map(Message::Guilds),
            Some(Page::Homestead) => self.homestead.view().map(Message::Homestead),
        };

        widget::container(content)
            .max_width(960)
            .height(Length::Fill)
            .apply(widget::container)
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .into()
    }

    /// Register subscriptions for this application.
    fn subscription(&self) -> Subscription<Self::Message> {
        // Watch for application configuration changes.
        self.core()
            .watch_config::<Config>(Self::APP_ID)
            .map(|update| {
                for why in update.errors {
                    eprintln!("app config error: {why:?}");
                }

                Message::UpdateConfig(update.config)
            })
    }

    /// Handles messages emitted by the application and its widgets.
    fn update(&mut self, message: Self::Message) -> Task<cosmic::Action<Self::Message>> {
        match message {
            Message::DatabaseOpened(Ok(db)) => {
                return Task::batch([
                    self.plants.set_database(db.clone()).map(plants_action),
                    self.guilds.set_database(db.clone()).map(guilds_action),
                    self.homestead.set_database(db).map(homestead_action),
                ]);
            }

            Message::DatabaseOpened(Err(why)) => {
                eprintln!("failed to open database: {why}");
                self.plants.set_database_error(why.clone());
                self.guilds.set_database_error(why.clone());
                self.homestead.set_database_error(why);
            }

            Message::Homestead(message) => {
                let (task, output) = self.homestead.update(message);
                match output {
                    homestead::Output::None => {}
                    homestead::Output::ShowDrawer => {
                        self.context_page = ContextPage::Planting;
                        self.set_show_context(true);
                    }
                    homestead::Output::CloseDrawer => {
                        if self.context_page == ContextPage::Planting {
                            self.set_show_context(false);
                        }
                    }
                }
                return task.map(homestead_action);
            }

            Message::Guilds(guilds::Message::ShowPlant(id)) => {
                return self.update(Message::OnPlantsPage(plants::Message::Select(id)));
            }

            Message::Guilds(message) => {
                return self.guilds.update(message).map(guilds_action);
            }

            Message::OnPlantsPage(message) => {
                let mut tasks = Vec::with_capacity(2);
                let plants_nav = self
                    .nav
                    .iter()
                    .find(|&id| matches!(self.nav.data::<Page>(id), Some(Page::Plants)));
                if let Some(id) = plants_nav
                    && !matches!(self.nav.active_data::<Page>(), Some(Page::Plants))
                {
                    tasks.push(self.on_nav_select(id));
                }
                tasks.push(self.update(Message::Plants(message)));
                return Task::batch(tasks);
            }

            Message::Plants(message) => {
                let (task, output) = self.plants.update(message);
                match output {
                    plants::Output::None => {}
                    plants::Output::ShowDrawer => {
                        self.context_page = ContextPage::Plant;
                        self.set_show_context(true);
                    }
                    plants::Output::CloseDrawer => {
                        if self.context_page == ContextPage::Plant {
                            self.set_show_context(false);
                        }
                    }
                    plants::Output::PlantsChanged => {
                        return Task::batch([
                            task.map(plants_action),
                            self.guilds.reload().map(guilds_action),
                        ]);
                    }
                }
                return task.map(plants_action);
            }

            Message::ToggleContextPage(context_page) => {
                if context_page == ContextPage::Planting {
                    // The planting drawer's close button discards the edit.
                    self.homestead.close_drawer();
                }
                if self.context_page == context_page {
                    // Toggle visibility of the context drawer when the page is the same.
                    self.toggle_show_context();
                } else {
                    // Open the context drawer to display the requested context page.
                    self.context_page = context_page;
                    self.set_show_context(true);
                }
            }

            Message::UpdateConfig(config) => {
                self.config = config;
            }

            Message::LaunchUrl(url) => match open::that_detached(&url) {
                Ok(()) => {}
                Err(err) => {
                    eprintln!("failed to open {url:?}: {err}");
                }
            },
        }
        Task::none()
    }

    /// Called when a nav item is selected.
    fn on_nav_select(&mut self, id: nav_bar::Id) -> Task<cosmic::Action<Self::Message>> {
        // Activate the page in the model.
        self.nav.activate(id);

        // Drawers belong to their page.
        if matches!(
            self.context_page,
            ContextPage::Plant | ContextPage::Planting
        ) {
            self.set_show_context(false);
            self.homestead.close_drawer();
        }

        // Pick up changes made on other pages.
        let reload = match self.nav.active_data::<Page>() {
            Some(Page::Guilds) => self.guilds.reload().map(guilds_action),
            Some(Page::Homestead) => self.homestead.reload().map(homestead_action),
            Some(Page::Plants) | None => Task::none(),
        };

        Task::batch([reload, self.update_title()])
    }
}

/// Wraps a plants page message for the COSMIC runtime.
fn plants_action(message: plants::Message) -> cosmic::Action<Message> {
    cosmic::Action::App(Message::Plants(message))
}

/// Wraps a guilds page message for the COSMIC runtime.
fn guilds_action(message: guilds::Message) -> cosmic::Action<Message> {
    cosmic::Action::App(Message::Guilds(message))
}

/// Wraps a homestead page message for the COSMIC runtime.
fn homestead_action(message: homestead::Message) -> cosmic::Action<Message> {
    cosmic::Action::App(Message::Homestead(message))
}

impl AppModel {
    /// Updates the header and window titles.
    pub fn update_title(&mut self) -> Task<cosmic::Action<Message>> {
        let mut window_title = fl!("app-title");

        if let Some(page) = self.nav.text(self.nav.active()) {
            window_title.push_str(" — ");
            window_title.push_str(page);
        }

        if let Some(id) = self.core.main_window_id() {
            self.set_window_title(window_title, id)
        } else {
            Task::none()
        }
    }
}

/// The page to display in the application.
pub enum Page {
    Plants,
    Guilds,
    Homestead,
}

/// The context page to display in the context drawer.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum ContextPage {
    #[default]
    About,
    Plant,
    Planting,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    About,
    AddPlant,
    RestoreHiddenPlants,
}

impl menu::action::MenuAction for MenuAction {
    type Message = Message;

    fn message(&self) -> Self::Message {
        match self {
            MenuAction::About => Message::ToggleContextPage(ContextPage::About),
            MenuAction::AddPlant => Message::OnPlantsPage(plants::Message::Add),
            MenuAction::RestoreHiddenPlants => {
                Message::OnPlantsPage(plants::Message::RestoreHidden)
            }
        }
    }
}
