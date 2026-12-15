//! The channels of a PipeWire node in the node's own port order (round 190rj). PipeWire hands out
//! registry ids as it likes, so the ports of a node can come with their ids out of order:
//! `port.id` (the port's place on its node) is the order; the registry id only breaks a tie.
//! Port of `core/PipeWireOrder.h`.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Port {
    pub index: i32,      // port.id (-1: not given)
    pub id: u32,         // the registry id
    pub channel: String, // audio.channel ("FL", "FR", "AUX0"...)
}

pub fn in_port_order(mut ports: Vec<Port>) -> Vec<String> {
    ports.sort_by_key(|p| (p.index, p.id)); // (stable)
    ports.into_iter().map(|p| p.channel).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(index: i32, id: u32, channel: &str) -> Port {
        Port { index, id, channel: channel.to_string() }
    }

    // hotfix01313_pipewire_channels_in_port_order
    #[test]
    fn channels_in_port_order() {
        let stereo = vec![p(1, 139, "FR"), p(0, 190, "FL")];
        let mut by_id = stereo.clone(); // (the order before the fix)
        by_id.sort_by_key(|a| a.id);
        assert_eq!(by_id.first().unwrap().channel, "FR");
        assert_eq!(in_port_order(stereo), vec!["FL", "FR"]);
        // the 16-channel source of the sweep: ids out of order, ports 0..15
        let ids: [u32; 16] = [210, 220, 160, 150, 170, 200, 145, 190, 90, 95, 230, 215, 140, 205, 180, 100];
        let mut aux: Vec<Port> = (0..16).map(|i| p(i, ids[i as usize], &format!("AUX{i}"))).collect();
        aux.reverse();
        let order = in_port_order(aux);
        assert_eq!(order.len(), 16);
        for (i, channel) in order.iter().enumerate().take(16) {
            assert_eq!(channel, &format!("AUX{i}"));
        }
        // a port without port.id keeps the registry's order among such ports
        assert_eq!(in_port_order(vec![p(-1, 9, "B"), p(-1, 3, "A")]), vec!["A", "B"]);
    }
}
