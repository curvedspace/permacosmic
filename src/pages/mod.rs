// SPDX-License-Identifier: MPL-2.0

pub mod calendar;
pub mod form;
pub mod guilds;
pub mod homestead;
pub mod journal;
pub mod journal_editor;
pub mod plant_editor;
pub mod planting_editor;
pub mod plants;
pub mod site_map;
pub mod task_editor;

/// The plant icon. COSMIC's icon theme has no plant icon, so it is bundled.
pub fn leaf_icon() -> cosmic::widget::icon::Handle {
    cosmic::widget::icon::from_svg_bytes(
        &include_bytes!("../../resources/icons/leaf-symbolic.svg")[..],
    )
    .symbolic(true)
}

/// What the app should do with a page's context drawer after a page message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawerOutput {
    None,
    ShowDrawer,
    CloseDrawer,
}

/// The site map icon. COSMIC's icon theme has no map icon, so it is bundled.
pub fn map_icon() -> cosmic::widget::icon::Handle {
    cosmic::widget::icon::from_svg_bytes(
        &include_bytes!("../../resources/icons/map-symbolic.svg")[..],
    )
    .symbolic(true)
}
