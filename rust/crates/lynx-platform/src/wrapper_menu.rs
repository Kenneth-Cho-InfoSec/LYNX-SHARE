//! FL's plugin wrapper menu (the ▸ at the top left of a plugin or channel window): one builder for every window that
//! has it, with FL's items in FL's order, each greyed when the window cannot do it. Port of the JUCE-free structure of
//! `src/ui/WrapperMenu.h`; showing the menu and running its actions are host glue.

/// One entry of a menu. Actions are ids the host runs; `None` greys the item (FL greys its own items the same way).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Item { text: String, action: Option<String>, ticked: bool, shortcut: Option<String> },
    Sub { text: String, items: Vec<Node>, enabled: bool },
    Section(String),
    Separator,
    ColumnBreak,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub piano_roll: Option<String>,
    pub replace: Vec<Node>,
    pub remove: Option<String>,
    pub presets: Vec<Node>,
    pub browse_presets: Option<String>,
    pub save_preset_as: Option<String>,
    pub add_to_database: Option<String>,
    pub display_preset_name: Option<bool>,
    pub toggle_display_preset_name: Option<String>,
    pub store_spare: Option<String>,
    pub flip_spare: Option<String>,
    pub link_all: Option<String>,
    pub browse_parameters: Option<String>,
    pub threaded: Option<bool>,
    pub smart_disable: Option<bool>,
    pub toggle_threaded: Option<String>,
    pub toggle_smart_disable: Option<String>,
    pub thumbnail: Option<String>,
    pub rename: Option<String>,
    pub change_colour: Vec<Node>,
    pub random_colour: Option<String>,
    pub change_icon: Option<String>,
    pub scaling: Vec<Node>,
    pub detached: Option<bool>,
    pub toggle_detached: Option<String>,
    pub help: Option<String>,
    pub show_help: bool,
    /// The Channel column (a channel's window only).
    pub channel: bool,
    pub save_channel_state: Option<String>,
    pub browse_channel_states: Option<String>,
    pub route_to_free_mixer_track: Option<String>,
    pub sample: Vec<Node>,
    /// LYNX's own items after FL's, under a line.
    pub extra: Vec<Node>,
}

impl Default for Spec {
    fn default() -> Self {
        Self { show_help: true, ..Self::default_values() }
    }
}

impl Spec {
    fn default_values() -> Self {
        Self {
            piano_roll: None,
            replace: Vec::new(),
            remove: None,
            presets: Vec::new(),
            browse_presets: None,
            save_preset_as: None,
            add_to_database: None,
            display_preset_name: None,
            toggle_display_preset_name: None,
            store_spare: None,
            flip_spare: None,
            link_all: None,
            browse_parameters: None,
            threaded: None,
            smart_disable: None,
            toggle_threaded: None,
            toggle_smart_disable: None,
            thumbnail: None,
            rename: None,
            change_colour: Vec::new(),
            random_colour: None,
            change_icon: None,
            scaling: Vec::new(),
            detached: None,
            toggle_detached: None,
            help: None,
            show_help: true,
            channel: false,
            save_channel_state: None,
            browse_channel_states: None,
            route_to_free_mixer_track: None,
            sample: Vec::new(),
            extra: Vec::new(),
        }
    }
}

fn item(text: &str, action: &Option<String>, ticked: bool, shortcut: Option<&str>) -> Node {
    Node::Item {
        text: text.to_string(),
        action: action.clone(),
        ticked,
        shortcut: shortcut.map(str::to_string),
    }
}

fn sub(text: &str, items: &[Node]) -> Node {
    Node::Sub { text: text.to_string(), items: items.to_vec(), enabled: !items.is_empty() }
}

/// FL's layout: two columns. Left: the wrapper's own items; right (a channel only): the Channel column.
pub fn build(s: &Spec) -> Vec<Node> {
    let mut m = Vec::new();
    m.push(item("Piano roll", &s.piano_roll, false, None));
    m.push(sub("Replace", &s.replace));
    m.push(item("Delete...", &s.remove, false, None));

    m.push(Node::Section("Presets".into()));
    m.push(sub("Presets", &s.presets));
    m.push(item("Browse presets", &s.browse_presets, false, None));
    m.push(item("Save preset as...", &s.save_preset_as, false, None));
    m.push(item("Add to plugin database (flag as favorite)", &s.add_to_database, false, None));
    m.push(item("Display preset name in preset selector", &s.toggle_display_preset_name, s.display_preset_name.unwrap_or(true), None));

    m.push(Node::Section("Spare state".into()));
    m.push(item("Store in spare state", &s.store_spare, false, None));
    m.push(item("Flip with spare state", &s.flip_spare, false, None));

    m.push(Node::Section("Parameters".into()));
    m.push(item("Link all parameters...", &s.link_all, false, None));
    m.push(item("Browse parameters", &s.browse_parameters, false, None));

    m.push(Node::Section("CPU".into()));
    m.push(item("Allow threaded processing", &s.toggle_threaded, s.threaded.unwrap_or(false), None));
    m.push(item("Smart disable", &s.toggle_smart_disable, s.smart_disable.unwrap_or(false), None));

    m.push(Node::Separator);
    m.push(item("Make editor thumbnail", &s.thumbnail, false, None));
    m.push(item("Rename, color and icon...", &s.rename, false, Some("F2")));
    m.push(sub("Change color...", &s.change_colour));
    m.push(item("Random color", &s.random_colour, false, None));
    m.push(item("Change icon...", &s.change_icon, false, None));

    m.push(Node::Separator);
    m.push(sub("Scaling", &s.scaling));
    m.push(item("Detached", &s.toggle_detached, s.detached.unwrap_or(false), None));
    if s.show_help {
        m.push(item("Help", &s.help, false, None));
    }

    if !s.extra.is_empty() {
        m.push(Node::Separator);
        m.extend(s.extra.iter().cloned());
    }

    if s.channel {
        m.push(Node::ColumnBreak);
        m.push(Node::Section("Channel".into()));
        m.push(item("Save channel state as...", &s.save_channel_state, false, None));
        m.push(item("Browse channel states", &s.browse_channel_states, false, None));
        m.push(Node::Separator);
        m.push(item("Route to free mixer track", &s.route_to_free_mixer_track, false, Some("Ctrl+L")));
        if !s.sample.is_empty() {
            m.push(sub("Sample", &s.sample));
        }
    }
    m
}

/// The enabled items of a menu, in order (what a test or a keyboard walk sees).
pub fn enabled_actions(menu: &[Node]) -> Vec<String> {
    let mut out = Vec::new();
    for node in menu {
        match node {
            Node::Item { action: Some(a), .. } => out.push(a.clone()),
            Node::Sub { items, enabled: true, .. } => out.extend(enabled_actions(items)),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fl_order_and_two_columns() {
        let spec = Spec { piano_roll: Some("pr".into()), channel: true, route_to_free_mixer_track: Some("route".into()), ..Spec::default() };
        let menu = build(&spec);
        assert_eq!(menu[0], Node::Item { text: "Piano roll".into(), action: Some("pr".into()), ticked: false, shortcut: None });
        assert_eq!(menu[1], Node::Sub { text: "Replace".into(), items: vec![], enabled: false });
        assert!(menu.contains(&Node::Section("Presets".into())));
        assert!(menu.contains(&Node::ColumnBreak));
        assert_eq!(menu.last().unwrap(), &Node::Item {
            text: "Route to free mixer track".into(),
            action: Some("route".into()),
            ticked: false,
            shortcut: Some("Ctrl+L".into())
        });
        // every section header comes in FL's order
        let headers: Vec<_> = menu.iter().filter_map(|n| if let Node::Section(t) = n { Some(t.as_str()) } else { None }).collect();
        assert_eq!(headers, ["Presets", "Spare state", "Parameters", "CPU", "Channel"]);
    }

    #[test]
    fn missing_actions_are_greyed_and_state_is_ticked() {
        let spec = Spec { display_preset_name: Some(false), threaded: Some(true), detached: Some(false), ..Spec::default() };
        let menu = build(&spec);
        assert!(menu.iter().any(|n| matches!(n, Node::Item { text, action: None, .. } if text == "Piano roll")));
        assert!(menu.iter().any(|n| matches!(n, Node::Item { text, ticked: false, .. } if text == "Display preset name in preset selector")));
        assert!(menu.iter().any(|n| matches!(n, Node::Item { text, ticked: true, .. } if text == "Allow threaded processing")));
        assert!(enabled_actions(&menu).is_empty());
    }

    #[test]
    fn help_sample_extra_and_snapshot() {
        let no_help = Spec { show_help: false, ..Spec::default() };
        assert!(!build(&no_help).iter().any(|n| matches!(n, Node::Item { text, .. } if text == "Help")));
        let with_sample = Spec {
            channel: true,
            sample: vec![Node::Item { text: "Open in editor".into(), action: Some("open".into()), ticked: false, shortcut: None }],
            extra: vec![Node::Item { text: "Pin on top".into(), action: Some("pin".into()), ticked: false, shortcut: None }],
            ..Spec::default()
        };
        let menu = build(&with_sample);
        let pin = menu.iter().position(|n| matches!(n, Node::Item { text, .. } if text == "Pin on top")).unwrap();
        let channel = menu.iter().position(|n| matches!(n, Node::ColumnBreak)).unwrap();
        assert!(pin < channel); // LYNX's own items stay in FL's left column
        assert!(menu.iter().any(|n| matches!(n, Node::Sub { text, .. } if text == "Sample")));
        assert_eq!(enabled_actions(&menu), ["pin", "open"]);
    }
}
