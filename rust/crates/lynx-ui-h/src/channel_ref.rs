//! Which channel a channel page edits. Port of the `ChannelRef` helper in
//! `src/ui/ChannelSettings.cpp`: a Channel Rack channel by index (a Patcher node's generator is the host's
//! business, its index −1 here).

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::Song;

/// A channel's name for the page's texts: "?" for no such channel, "Channel n" (1-based) when it has
/// no name, else the name.
pub fn channel_name(song: &Song, channel: i32) -> String {
    if channel < 0 || channel as usize >= song.channels.size() {
        return "?".into();
    }
    let name = &song.channels[channel as usize].name;
    if name.is_empty() { format!("Channel {}", channel + 1) } else { name.clone() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelRef {
    /// The Channel Rack index, or −1 for a Patcher node.
    pub index: i32,
}

impl ChannelRef {
    pub fn rack(channel: i32) -> Self {
        Self { index: channel }
    }

    pub fn node() -> Self {
        Self { index: -1 }
    }

    pub fn is_node(&self) -> bool {
        self.index < 0
    }

    pub fn get<'a>(&self, song: &'a Song) -> Option<&'a ChannelDef> {
        if self.index < 0 { None } else { song.channels.get(self.index as usize) }
    }

    /// Runs `change` on the channel, as one undoable edit; false when there is no such channel.
    pub fn edit(&self, song: &mut Song, change: impl FnOnce(&mut ChannelDef)) -> bool {
        if self.index < 0 {
            return false;
        }
        if self.index < 0 || self.index as usize >= song.channels.size() {
            return false;
        }
        change(&mut song.channels[self.index as usize]);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rack_ref_edits_the_channel() {
        let mut song = Song::default();
        song.channels.push(ChannelDef { name: "Kick".into(), ..Default::default() });
        let r = ChannelRef::rack(0);
        assert_eq!(r.get(&song).map(|d| d.name.as_str()), Some("Kick"));
        assert!(r.edit(&mut song, |d| d.volume = 0.3));
        assert_eq!(song.channels[0].volume, 0.3);
        assert!(!ChannelRef::rack(4).edit(&mut song, |_| {}));
        assert!(ChannelRef::rack(4).get(&song).is_none());
    }

    #[test]
    fn channel_names_fall_back_to_their_number() {
        let mut song = Song::default();
        assert_eq!(channel_name(&song, 0), "?");
        song.channels.push(ChannelDef::default());
        song.channels.push(ChannelDef { name: "Kick".into(), ..Default::default() });
        assert_eq!(channel_name(&song, 0), "Channel 1");
        assert_eq!(channel_name(&song, 1), "Kick");
        assert_eq!(channel_name(&song, 2), "?");
        assert_eq!(channel_name(&song, -1), "?");
    }

    #[test]
    fn node_ref_has_no_rack_index() {
        let song = Song::default();
        let n = ChannelRef::node();
        assert!(n.is_node());
        assert!(n.get(&song).is_none());
        assert!(!ChannelRef::rack(0).is_node());
    }
}
