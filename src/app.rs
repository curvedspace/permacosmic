// SPDX-License-Identifier: MPL-2.0

use crate::config::Config;
use crate::db::Database;
use crate::fl;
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
    /// The local database, once it has been opened.
    db: Option<Database>,
    /// The plant database page.
    plants: PlantsPage,
}

/// Messages emitted by the application and its widgets.
#[derive(Debug, Clone)]
pub enum Message {
    DatabaseOpened(Result<Database, String>),
    LaunchUrl(String),
    Plants(plants::Message),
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
            db: None,
            plants: PlantsPage::default(),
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
        let menu_bar = menu::bar(vec![menu::Tree::with_children(
            menu::root(fl!("view")).apply(Element::from),
            menu::items(
                &self.key_binds,
                vec![menu::Item::Button(fl!("about"), None, MenuAction::About)],
            ),
        )]);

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
            ContextPage::PlantDetail => {
                let title = self
                    .plants
                    .selected()
                    .map_or_else(String::new, |plant| plant.common_name.clone());
                widget::context_drawer(
                    self.plants.detail_view().map(Message::Plants),
                    Message::ToggleContextPage(ContextPage::PlantDetail),
                )
                .title(title)
            }
        }
    }

    /// Describes the interface based on the current state of the application model.
    fn view(&self) -> Element<'_, Self::Message> {
        let content: Element<_> = match self.nav.active_data::<Page>() {
            Some(Page::Plants) | None => self.plants.view().map(Message::Plants),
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
                self.db = Some(db.clone());
                return cosmic::task::future(async move {
                    let loaded = tokio::task::spawn_blocking(move || db.plants()).await;
                    Message::Plants(plants::Message::Loaded(match loaded {
                        Ok(result) => result.map_err(|why| why.to_string()),
                        Err(why) => Err(why.to_string()),
                    }))
                });
            }

            Message::DatabaseOpened(Err(why)) => {
                eprintln!("failed to open database: {why}");
                self.plants.update(plants::Message::Loaded(Err(why)));
            }

            Message::Plants(message) => match self.plants.update(message) {
                plants::Action::None => {}
                plants::Action::ShowDetail => {
                    self.context_page = ContextPage::PlantDetail;
                    self.set_show_context(true);
                }
            },

            Message::ToggleContextPage(context_page) => {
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

        self.update_title()
    }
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
}

/// The context page to display in the context drawer.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum ContextPage {
    #[default]
    About,
    PlantDetail,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    About,
}

impl menu::action::MenuAction for MenuAction {
    type Message = Message;

    fn message(&self) -> Self::Message {
        match self {
            MenuAction::About => Message::ToggleContextPage(ContextPage::About),
        }
    }
}
