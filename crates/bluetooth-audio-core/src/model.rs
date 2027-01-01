use crate::{Address, DeviceName, DiscoveryTable};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ScanState {
    #[default]
    Idle,
    Starting,
    Scanning,
    Stopping,
    Failed,
}
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    WaitingForScanStop,
    CheckingBond,
    RemovingBond,
    Pairing,
    Connecting,
    Configuring,
    Ready,
    Disconnecting,
    Failed,
}
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BondState {
    #[default]
    Unknown,
    NotBonded,
    Bonding,
    Bonded,
    Failed,
}
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum StreamState {
    #[default]
    Idle,
    Discovering,
    ReadingCapabilities,
    Configuring,
    Opening,
    Open,
    Starting,
    Streaming,
    Suspending,
    Failed,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    pub address: Address,
    pub name: DeviceName,
    pub rssi: i32,
    pub class_of_device: u32,
    pub bond: BondState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub generation: u32,
    pub scan: ScanState,
    pub connection: ConnectionState,
    pub stream: StreamState,
    pub devices: DiscoveryTable,
    pub selected: Option<Peer>,
    pub connected: Option<Peer>,
    /// Last successfully paired headset, retained across disconnects and restored at startup.
    pub remembered: Option<Peer>,
    pub last_error: i32,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            generation: 1,
            scan: ScanState::Idle,
            connection: ConnectionState::Disconnected,
            stream: StreamState::Idle,
            devices: DiscoveryTable::default(),
            selected: None,
            connected: None,
            remembered: None,
            last_error: 0,
        }
    }
}

impl Model {
    pub fn touch(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
    }
}
