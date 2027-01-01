use canopus_bluetooth_audio_core::{
    Address, BondPreparation, ConnectionState, Controller, DiscoveredDevice, Peer, Platform,
};

#[derive(Default)]
struct Fake {
    calls: [u8; 8],
    len: usize,
    removal_pending: bool,
    bonded: bool,
    fail_disconnect: bool,
}
impl Fake {
    fn push(&mut self, value: u8) {
        self.calls[self.len] = value;
        self.len += 1;
    }
}
impl Platform for Fake {
    type Error = ();
    fn start_discovery(&mut self, _: u8) -> Result<(), Self::Error> {
        self.push(1);
        Ok(())
    }
    fn stop_discovery(&mut self) -> Result<(), Self::Error> {
        self.push(2);
        Ok(())
    }
    fn prepare_bond(
        &mut self,
        _: Address,
        force_pair: bool,
    ) -> Result<BondPreparation, Self::Error> {
        self.push(3);
        Ok(if self.bonded && !force_pair {
            BondPreparation::Bonded
        } else if self.removal_pending {
            BondPreparation::Removing
        } else {
            BondPreparation::Pair
        })
    }
    fn create_bond(&mut self, _: Address) -> Result<(), Self::Error> {
        self.push(4);
        Ok(())
    }
    fn connect_avdtp(&mut self, _: Address) -> Result<(), Self::Error> {
        self.push(5);
        Ok(())
    }
    fn disconnect_avdtp(&mut self, _: Address) -> Result<(), Self::Error> {
        self.push(6);
        if self.fail_disconnect {
            Err(())
        } else {
            Ok(())
        }
    }
}
fn result() -> DiscoveredDevice {
    DiscoveredDevice {
        address: Address::new([1, 2, 3, 4, 5, 6]),
        rssi: -30,
        ..Default::default()
    }
}

#[test]
fn selection_stops_scan_before_pairing() {
    let mut c = Controller::new(Fake::default());
    c.start_scan().unwrap();
    c.discovery_result(result());
    c.select(0).unwrap();
    assert_eq!(c.model.connection, ConnectionState::WaitingForScanStop);
    assert_eq!(&c.platform().calls[..2], &[1, 2]);
    c.discovery_stopped().unwrap();
    assert_eq!(c.model.connection, ConnectionState::Pairing);
    assert_eq!(&c.platform().calls[..4], &[1, 2, 3, 4]);
    c.bond_complete(result().address, true).unwrap();
    assert_eq!(&c.platform().calls[..5], &[1, 2, 3, 4, 5]);
}

#[test]
fn explicit_pair_again_waits_for_removal_before_fresh_pair() {
    let mut c = Controller::new(Fake {
        removal_pending: true,
        bonded: true,
        ..Default::default()
    });
    c.model.devices.begin_scan();
    c.discovery_result(result());
    c.model.remembered = Some(Peer {
        address: result().address,
        ..Peer::default()
    });
    c.pair_again().unwrap();
    assert_eq!(c.model.connection, ConnectionState::RemovingBond);
    assert_eq!(&c.platform().calls[..1], &[3]);
    c.bond_removed(result().address, true).unwrap();
    assert_eq!(c.model.connection, ConnectionState::Pairing);
    assert_eq!(&c.platform().calls[..2], &[3, 4]);
    c.bond_complete(result().address, true).unwrap();
    assert_eq!(&c.platform().calls[..3], &[3, 4, 5]);
}

fn peer(last_byte: u8) -> Peer {
    Peer {
        address: Address::new([1, 2, 3, 4, 5, last_byte]),
        ..Peer::default()
    }
}

#[test]
fn any_paired_headphones_can_be_called() {
    let mut c = Controller::new(Fake {
        bonded: true,
        ..Default::default()
    });
    c.model.remembered = Some(peer(6));
    c.call(peer(7)).unwrap();
    assert_eq!(c.model.connection, ConnectionState::Connecting);
    // While these are called or connected, nobody else is.
    c.call(peer(6)).unwrap();
    assert_eq!(c.model.selected, Some(peer(7)));
    c.connected(peer(7).address);
    c.stream_ready();
    c.call(peer(6)).unwrap();
    assert_eq!(c.model.connected.unwrap().address, peer(7).address);
    // From now on Play calls these.
    assert_eq!(c.model.remembered.unwrap().address, peer(7).address);
    assert_eq!(&c.platform().calls[..c.platform().len], &[3, 5]);
}

#[test]
fn forgotten_headphones_are_not_called_again() {
    let new = || {
        let mut c = Controller::new(Fake {
            bonded: true,
            ..Default::default()
        });
        c.model.remembered = Some(peer(6));
        c
    };
    // Nobody has called them since the start: the next ones take their place, if there are any.
    for next in [Some(peer(7)), None] {
        let mut c = new();
        assert!(c.forget(peer(6).address, next));
        assert_eq!(c.model.remembered, next);
        c.reconnect().unwrap();
        assert_eq!(c.model.selected, next);
    }
    // Others are not touched.
    let mut c = new();
    assert!(c.forget(peer(9).address, None));
    assert_eq!(c.model.remembered, Some(peer(6)));
    // Not while they are being called, connected or hanging up.
    c.reconnect().unwrap();
    assert!(!c.forget(peer(6).address, None));
    c.connected(peer(6).address);
    assert!(!c.forget(peer(6).address, None));
    c.stream_ready();
    c.disconnect().unwrap();
    assert!(!c.forget(peer(6).address, None));
    // Others can go even then.
    assert!(c.forget(peer(8).address, None));
    assert_eq!(c.model.remembered.unwrap().address, peer(6).address);
    c.disconnected(peer(6).address);
    assert!(c.forget(peer(6).address, None));
    assert_eq!(c.model.remembered, None);

    // After a call that came to nothing there is nobody left to pair again with.
    let mut c = new();
    c.reconnect().unwrap();
    c.disconnected(peer(6).address);
    assert_eq!(c.model.connection, ConnectionState::Failed);
    assert!(c.forget(peer(6).address, None));
    assert_eq!(c.model.connection, ConnectionState::Disconnected);
    let calls = c.platform().len;
    c.pair_again().unwrap();
    c.reconnect().unwrap();
    assert_eq!(c.platform().len, calls);
}

#[test]
fn retained_bond_reconnects_without_discovery_removal_or_pairing() {
    let mut c = Controller::new(Fake {
        removal_pending: true,
        bonded: true,
        ..Default::default()
    });
    let peer = Peer {
        address: result().address,
        ..Peer::default()
    };
    c.model.remembered = Some(peer);
    c.reconnect().unwrap();
    assert_eq!(c.model.connection, ConnectionState::Connecting);
    assert_eq!(&c.platform().calls[..c.platform().len], &[3, 5]);
    // Old pairing/removal callbacks cannot turn this into a fresh-pair transaction.
    c.bond_removed(peer.address, true).unwrap();
    c.bond_complete(peer.address, false).unwrap();
    assert_eq!(c.model.connection, ConnectionState::Connecting);
    c.connected(peer.address);
    c.stream_ready();
    c.disconnected(peer.address);
    assert_eq!(c.model.remembered.unwrap().address, peer.address);
    c.reconnect().unwrap();
    assert_eq!(&c.platform().calls[..c.platform().len], &[3, 5, 3, 5]);
}

#[test]
fn scanning_selection_also_reuses_a_retained_bond() {
    let mut c = Controller::new(Fake {
        bonded: true,
        ..Default::default()
    });
    c.start_scan().unwrap();
    c.discovery_result(result());
    c.select(0).unwrap();
    assert_eq!(&c.platform().calls[..c.platform().len], &[1, 2]);
    c.discovery_stopped().unwrap();
    assert_eq!(c.model.connection, ConnectionState::Connecting);
    assert_eq!(&c.platform().calls[..c.platform().len], &[1, 2, 3, 5]);
}

#[test]
fn disconnect_failure_restores_ready_state() {
    let mut c = Controller::new(Fake {
        fail_disconnect: true,
        ..Default::default()
    });
    let peer = Peer {
        address: result().address,
        ..Default::default()
    };
    c.model.selected = Some(peer);
    c.connected(peer.address);
    c.stream_ready();
    let connected = c.model.connected;

    assert!(c.disconnect().is_err());
    assert_eq!(c.model.connection, ConnectionState::Ready);
    assert_eq!(c.model.connected, connected);
    assert_eq!(&c.platform().calls[..1], &[6]);
}

#[test]
fn stale_bond_callback_is_ignored() {
    let mut c = Controller::new(Fake::default());
    c.model.devices.begin_scan();
    c.discovery_result(result());
    c.select(0).unwrap();
    c.bond_complete(Address::new([9; 6]), true).unwrap();
    assert_eq!(c.platform().len, 2);
}

#[test]
fn headphones_that_never_answer_can_be_tried_again() {
    let mut c = Controller::new(Fake {
        bonded: true,
        ..Default::default()
    });
    let peer = Peer {
        address: result().address,
        ..Peer::default()
    };
    c.model.remembered = Some(peer);
    c.reconnect().unwrap();
    assert_eq!(c.model.connection, ConnectionState::Connecting);
    // Another device's channel closing says nothing about this attempt.
    c.disconnected(Address::new([9; 6]));
    assert_eq!(c.model.connection, ConnectionState::Connecting);
    c.disconnected(peer.address);
    assert_eq!(c.model.connection, ConnectionState::Failed);
    c.reconnect().unwrap();
    assert_eq!(c.model.connection, ConnectionState::Connecting);
}
