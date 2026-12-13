//! The channel window's ▸ wrapper menu and its small dialogs as data.
//!
//! Port of `ChannelFrame::buildWrapperMenu` and the preset dialogs of `ChannelPresetBar` in
//! `src/ui/ChannelSettings.cpp` (`wrappermenu::Spec` itself lives with the host). The items are the ones
//! this window contributes; the Channel Rack's own items arrive through `extra`.

/// What a menu item does when clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WrapperAction {
    Rename,
    SavePresetAs,
    BrowsePresets,
    ShowHelp { url: String },
    /// The waveform's own menu.
    SampleMenu,
    LinkAllParameters,
    BrowseParameters { channel: i32 },
    RouteToFreeMixerTrack,
    /// The scaling submenu.
    Scaling,
    /// The window is the system's, not docked.
    Detached,
    /// Switches the engine's data set.
    UseDataSource { path: String, own: bool },
    /// An item the Channel Rack (or another part) added.
    Extra { label: String },
}

/// The engine's data-set switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSourceItem {
    /// The channel uses LYNX's own data now.
    pub own: bool,
    /// The path to switch to (empty = unavailable).
    pub path: String,
}

/// What the wrapper menu needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WrapperSpec {
    pub channel: i32,
    pub has_presets: bool,
    pub can_save_preset: bool,
    pub has_locate_handler: bool,
    pub preset_folder: String,
    pub show_help: bool,
    pub help_url: String,
    pub sample_channel: bool,
    pub slicex: bool,
    pub browse_parameters: bool,
    pub scaling: bool,
    pub detached: bool,
    pub rename: bool,
    pub data_source: Option<DataSourceItem>,
    pub extra: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrapperItemId {
    Rename,
    Presets,
    SavePresetAs,
    BrowsePresets,
    Help,
    Sample,
    LinkAll,
    BrowseParameters,
    RouteToFreeMixerTrack,
    Scaling,
    Detached,
    UseFlData,
    UseLynxData,
    Extra(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrapperItem {
    pub id: WrapperItemId,
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
}

impl WrapperItem {
    pub fn action(&self, spec: &WrapperSpec) -> WrapperAction {
        match self.id {
            WrapperItemId::Rename => WrapperAction::Rename,
            WrapperItemId::Presets => WrapperAction::Extra { label: "Presets".into() },
            WrapperItemId::SavePresetAs => WrapperAction::SavePresetAs,
            WrapperItemId::BrowsePresets => WrapperAction::BrowsePresets,
            WrapperItemId::Help => WrapperAction::ShowHelp { url: spec.help_url.clone() },
            WrapperItemId::Sample => WrapperAction::SampleMenu,
            WrapperItemId::LinkAll => WrapperAction::LinkAllParameters,
            WrapperItemId::BrowseParameters => WrapperAction::BrowseParameters { channel: spec.channel },
            WrapperItemId::RouteToFreeMixerTrack => WrapperAction::RouteToFreeMixerTrack,
            WrapperItemId::Scaling => WrapperAction::Scaling,
            WrapperItemId::Detached => WrapperAction::Detached,
            WrapperItemId::UseFlData => WrapperAction::UseDataSource { path: spec.data_source.as_ref().map(|d| d.path.clone()).unwrap_or_default(), own: false },
            WrapperItemId::UseLynxData => WrapperAction::UseDataSource { path: spec.data_source.as_ref().map(|d| d.path.clone()).unwrap_or_default(), own: true },
            WrapperItemId::Extra(i) => WrapperAction::Extra { label: spec.extra.get(i).cloned().unwrap_or_default() },
        }
    }
}

/// The items this window adds, in the C++ order.
pub fn build(spec: &WrapperSpec) -> Vec<WrapperItem> {
    let mut out = Vec::new();
    if spec.rename {
        out.push(WrapperItem { id: WrapperItemId::Rename, label: "Rename and color".into(), enabled: true, checked: false });
    }
    if spec.has_presets {
        out.push(WrapperItem { id: WrapperItemId::Presets, label: "Presets".into(), enabled: true, checked: false });
        out.push(WrapperItem { id: WrapperItemId::SavePresetAs, label: "Save preset as...".into(), enabled: true, checked: false });
    }
    if spec.can_save_preset && spec.has_locate_handler {
        out.push(WrapperItem { id: WrapperItemId::BrowsePresets, label: "Browse presets".into(), enabled: true, checked: false });
    }
    if spec.show_help {
        out.push(WrapperItem { id: WrapperItemId::Help, label: "Help".into(), enabled: !spec.help_url.is_empty(), checked: false });
    }
    if spec.sample_channel {
        out.push(WrapperItem { id: WrapperItemId::Sample, label: "Sample".into(), enabled: true, checked: false });
    }
    if spec.slicex {
        out.push(WrapperItem { id: WrapperItemId::LinkAll, label: "Link all parameters...".into(), enabled: true, checked: false });
        if spec.browse_parameters {
            out.push(WrapperItem { id: WrapperItemId::BrowseParameters, label: "Browse parameters".into(), enabled: true, checked: false });
        }
    }
    out.push(WrapperItem { id: WrapperItemId::RouteToFreeMixerTrack, label: "Route to free mixer track".into(), enabled: true, checked: false });
    if spec.scaling {
        out.push(WrapperItem { id: WrapperItemId::Scaling, label: "Scaling".into(), enabled: true, checked: false });
    }
    if spec.detached {
        out.push(WrapperItem { id: WrapperItemId::Detached, label: "Detached".into(), enabled: true, checked: true });
    }
    if let Some(data) = &spec.data_source {
        out.push(WrapperItem {
            id: if data.own { WrapperItemId::UseFlData } else { WrapperItemId::UseLynxData },
            label: if data.own { "Use FL Studio's data".into() } else { "Use LYNX SHARE's own data".into() },
            enabled: !data.path.is_empty(),
            checked: false,
        });
    }
    for (i, label) in spec.extra.iter().enumerate() {
        out.push(WrapperItem { id: WrapperItemId::Extra(i), label: label.clone(), enabled: true, checked: false });
    }
    out
}

/// What the menu would do for a click on item `index` (None when it is disabled).
pub fn action_at(spec: &WrapperSpec, index: usize) -> Option<WrapperAction> {
    let items = build(spec);
    let item = items.get(index)?;
    if !item.enabled {
        return None;
    }
    Some(item.action(spec))
}

/// The action of a menu id under `spec` (None when the window does not contribute that item, or
/// the item is disabled): the host's menu dispatch is this table, nothing else.
pub fn action_for_id(spec: &WrapperSpec, id: WrapperItemId) -> Option<WrapperAction> {
    build(spec).into_iter().find(|i| i.id == id && i.enabled).map(|i| i.action(spec))
}

/// The "Save preset..." dialog's state: the name box, then the error when the save fails.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavePresetDialog {
    pub open: bool,
    pub name: String,
    pub error: Option<String>,
}

impl SavePresetDialog {
    /// Opens with the current preset's name (or the channel's).
    pub fn prompt(default_name: &str) -> Self {
        Self { open: true, name: default_name.to_owned(), error: None }
    }

    /// Checks the typed name: empty is refused, the name is trimmed.
    pub fn submit(&mut self) -> Result<String, String> {
        let name = self.name.trim();
        if name.is_empty() {
            let error = "The preset needs a name".to_owned();
            self.error = Some(error.clone());
            return Err(error);
        }
        self.open = false;
        self.error = None;
        Ok(name.to_owned())
    }

    /// The save reported an error.
    pub fn failed(&mut self, error: &str) {
        self.error = Some(error.to_owned());
        self.open = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_spec_lists_the_items_in_order() {
        let spec = WrapperSpec {
            channel: 4,
            has_presets: true,
            can_save_preset: true,
            has_locate_handler: true,
            preset_folder: "/p".into(),
            show_help: true,
            help_url: "https://wiki".into(),
            sample_channel: false,
            slicex: true,
            browse_parameters: true,
            scaling: true,
            detached: false,
            rename: true,
            data_source: Some(DataSourceItem { own: false, path: "/data".into() }),
            extra: vec!["Channel settings".into()],
        };
        let items = build(&spec);
        let ids: Vec<WrapperItemId> = items.iter().map(|i| i.id).collect();
        assert_eq!(
            ids,
            vec![
                WrapperItemId::Rename,
                WrapperItemId::Presets,
                WrapperItemId::SavePresetAs,
                WrapperItemId::BrowsePresets,
                WrapperItemId::Help,
                WrapperItemId::LinkAll,
                WrapperItemId::BrowseParameters,
                WrapperItemId::RouteToFreeMixerTrack,
                WrapperItemId::Scaling,
                WrapperItemId::UseLynxData,
                WrapperItemId::Extra(0),
            ]
        );
        assert_eq!(action_at(&spec, 4), Some(WrapperAction::ShowHelp { url: "https://wiki".into() }));
        assert_eq!(action_at(&spec, 9), Some(WrapperAction::UseDataSource { path: "/data".into(), own: true }));
        assert_eq!(action_at(&spec, 99), None);
    }

    #[test]
    fn a_sample_channel_has_no_help_but_its_sample_menu() {
        let spec = WrapperSpec { show_help: false, sample_channel: true, help_url: "x".into(), ..Default::default() };
        let items = build(&spec);
        assert!(!items.iter().any(|i| i.id == WrapperItemId::Help));
        assert!(items.iter().any(|i| i.id == WrapperItemId::Sample));
        assert_eq!(action_at(&spec, 0), Some(WrapperAction::SampleMenu));
    }

    #[test]
    fn the_data_source_item_follows_the_state() {
        let mut spec = WrapperSpec { data_source: Some(DataSourceItem { own: true, path: "/fl".into() }), ..Default::default() };
        let item = build(&spec).into_iter().find(|i| matches!(i.id, WrapperItemId::UseFlData | WrapperItemId::UseLynxData)).unwrap();
        assert_eq!(item.id, WrapperItemId::UseFlData);
        assert_eq!(item.label, "Use FL Studio's data");
        assert_eq!(item.action(&spec), WrapperAction::UseDataSource { path: "/fl".into(), own: false });
        spec.data_source = Some(DataSourceItem { own: true, path: String::new() });
        let items = build(&spec);
        let at = items.iter().position(|i| matches!(i.id, WrapperItemId::UseFlData | WrapperItemId::UseLynxData)).unwrap();
        assert!(!items[at].enabled);
        assert_eq!(action_at(&spec, at), None); // disabled
    }

    #[test]
    fn presets_only_with_a_preset_bar_and_browse_with_a_folder() {
        let spec = WrapperSpec { has_presets: true, can_save_preset: true, has_locate_handler: false, ..Default::default() };
        let ids: Vec<WrapperItemId> = build(&spec).iter().map(|i| i.id).collect();
        assert!(ids.contains(&WrapperItemId::Presets));
        assert!(!ids.contains(&WrapperItemId::BrowsePresets));
        let spec = WrapperSpec { can_save_preset: true, has_locate_handler: true, ..Default::default() };
        assert!(build(&spec).iter().any(|i| i.id == WrapperItemId::BrowsePresets));
    }

    #[test]
    fn the_scaling_and_detached_items_are_the_window_s() {
        let spec = WrapperSpec { scaling: true, detached: true, ..Default::default() };
        let items = build(&spec);
        assert_eq!(items.iter().find(|i| i.id == WrapperItemId::Scaling).unwrap().label, "Scaling");
        let detached = items.iter().find(|i| i.id == WrapperItemId::Detached).unwrap();
        assert!(detached.checked);
        assert_eq!(detached.action(&spec), WrapperAction::Detached);
    }

    #[test]
    fn dispatch_by_id_matches_the_list() {
        let spec = WrapperSpec { scaling: true, sample_channel: true, ..Default::default() };
        assert_eq!(action_for_id(&spec, WrapperItemId::Scaling), Some(WrapperAction::Scaling));
        assert_eq!(action_for_id(&spec, WrapperItemId::Sample), Some(WrapperAction::SampleMenu));
        assert_eq!(action_for_id(&spec, WrapperItemId::Help), None); // not contributed
        let no_data = WrapperSpec { data_source: Some(DataSourceItem { own: false, path: String::new() }), ..Default::default() };
        assert_eq!(action_for_id(&no_data, WrapperItemId::UseLynxData), None); // contributed but disabled
    }

    #[test]
    fn save_preset_dialog_state() {
        let mut d = SavePresetDialog::prompt("Kick");
        assert!(d.open);
        assert_eq!(d.name, "Kick");
        d.name = "  My Kick  ".into();
        assert_eq!(d.submit(), Ok("My Kick".into()));
        assert!(!d.open);
        let mut e = SavePresetDialog::prompt("");
        assert!(e.submit().is_err());
        assert!(e.open && e.error.is_some());
        e.name = "Pad".into();
        e.failed("disk full");
        assert_eq!(e.error.as_deref(), Some("disk full"));
        assert!(e.open);
        assert_eq!(e.submit(), Ok("Pad".into()));
        assert!(e.error.is_none());
    }
}
