//! Port of `src/core/PipeWireOrder.h`: the channels of a PipeWire node in the node's own port order.
//!
//! PipeWire hands out registry ids as it likes (it reuses freed ones), so the ports of a node can come with their
//! ids out of order: a stereo sink whose FR port has a lower id than FL would play LYNX's left channel on the
//! right, a 16-channel source would record In 1 = AUX8. `port.id` (the port's place on its node) is the order;
//! the registry id only breaks a tie (a port without `port.id`).

/// One port of a PipeWire node as the registry describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub index: i32,        // port.id (-1: not given)
    pub id: u32,          // the registry id
    pub channel: String,  // audio.channel ("FL", "FR", "AUX0"...)
}

/// The channels in the node's own port order.
pub fn in_port_order(mut ports: Vec<Port>) -> Vec<String> {
    ports.sort_by(|a, b| (a.index, a.id).cmp(&(b.index, b.id)));
    ports.into_iter().map(|p| p.channel).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipewire_channels_in_port_order() {
        let stereo = vec![
            Port { index: 1, id: 139, channel: "FR".into() },
            Port { index: 0, id: 190, channel: "FL".into() },
        ];
        let mut by_id = stereo.clone();
        by_id.sort_by_key(|p| p.id);
        assert_eq!(by_id[0].channel, "FR"); // (the order before the fix)
        assert_eq!(in_port_order(stereo), vec!["FL", "FR"]);

        // the 16-channel source of the sweep: ids out of order, ports 0..15
        let ids: [u32; 16] = [210, 220, 160, 150, 170, 200, 145, 190, 90, 95, 230, 215, 140, 205, 180, 100];
        let mut aux: Vec<Port> = (0..16)
            .map(|i| Port { index: i, id: ids[i as usize], channel: format!("AUX{i}") })
            .collect();
        aux.reverse();
        let order = in_port_order(aux);
        assert_eq!(order.len(), 16);
        for i in 0..16 {
            assert_eq!(order[i], format!("AUX{i}"));
        }

        // a port without port.id keeps the registry's order among such ports
        let unordered = vec![
            Port { index: -1, id: 9, channel: "B".into() },
            Port { index: -1, id: 3, channel: "A".into() },
        ];
        assert_eq!(in_port_order(unordered), vec!["A", "B"]);
    }
}
