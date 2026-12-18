use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::ai::{AiConfig, AiInsights};
use crate::domain::{
    ConnectionState, DiagnosticScanEntry, DiagnosticScanResult, DiagnosticScanScope,
    DiscoveryState, DomainMessage, DomainState, DtcService, O2Reading,
};
use crate::nhtsa::NhtsaVehicle;
use crate::scanner::{DeviceKind, DiscoveredDevice, ScanEvent};
use crate::widget::config::DashboardConfig;
use crate::widget::edit_mode::EditModeState;
use obd2_core::protocol::service::ReadinessStatus;

use obd2_core::adapter::AdapterInfo;
use obd2_core::protocol::dtc::Dtc;
use obd2_core::protocol::enhanced::Reading;
use obd2_core::protocol::pid::Pid;
use obd2_core::transport::CaptureMetadata;
use obd2_core::vehicle::ModuleId;
use obd2_dash::gm_active::{GmActiveTestCommand, GmActiveTestResult};
use obd2_dash::profiles::{ProfileEvidenceRecord, ProfileStateSnapshot};

/// Commands sent from the UI thread to the session task for raw capture control.
pub enum CaptureCommand {
    Start {
        path: PathBuf,
        metadata: CaptureMetadata,
    },
    Stop,
}

/// Commands sent from the UI thread to the session task for diagnostics.
pub enum DiagnosticCommand {
    ClearAll,
    ClearOnModule(ModuleId),
    FetchFreezeFrame {
        dtc_code: String,
        pids: Vec<Pid>,
    },
    #[allow(dead_code)]
    GmActiveTest(GmActiveTestCommand),
}

/// Shared handle for raw protocol capture state.
/// Arc-wrapped so the session task and main thread can coordinate.
#[derive(Debug, Clone)]
pub struct CaptureHandle {
    active: Arc<AtomicBool>,
    recordings_dir: Arc<PathBuf>,
}

impl CaptureHandle {
    pub fn new(recordings_dir: PathBuf) -> Self {
        Self {
            active: Arc::new(AtomicBool::new(false)),
            recordings_dir: Arc::new(recordings_dir),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
    }

    pub fn recordings_dir(&self) -> &Path {
        &self.recordings_dir
    }
}

/// Messages flowing into the app state (TEA / Elm-style).
#[derive(Debug)]
pub enum Message {
    // Domain (forwarded to DomainState)
    PidUpdate(Pid, Reading),
    VoltageUpdate(f64),
    DtcUpdate(Vec<Dtc>),
    FaultIdentity(Option<String>),
    DiagnosticScanUpdate(Vec<DiagnosticScanEntry>, Vec<Dtc>),
    ConnectionStatus(ConnectionState),
    DiscoveryUpdated(DiscoveryState),
    AdapterDetected(AdapterInfo),
    Error(String),
    ProfileStateUpdate(ProfileStateSnapshot),
    IdentityConfidenceWarning(String),
    // UI-only
    VinDetected(String, Option<Box<obd2_db::models::VehicleInfo>>),
    DeviceFound(DiscoveredDevice),
    ScanComplete,
    StartConnect(DeviceKind),
    Tick,
    Quit,
    // Vehicle identification
    NhtsaResult(String, NhtsaVehicle),
    // AI analysis
    AiAnalysisComplete(AiInsights),
    AiAnalysisError(String),
    // Enhanced PIDs
    EnhancedPidUpdate {
        did: u16,
        module: String,
        name: String,
        value: f64,
        unit: String,
        confidence: Option<String>,
        evidence: Option<String>,
    },
    EnhancedPidTarget {
        did: u16,
        module: String,
        name: String,
        unit: String,
        confidence: Option<String>,
        evidence: Option<String>,
    },
    EnhancedPidError {
        did: u16,
        module: String,
        name: String,
        unit: String,
        error: String,
        confidence: Option<String>,
        evidence: Option<String>,
    },
    // O2 sensor monitoring
    O2MonitoringUpdate(Vec<O2Reading>),
    // Readiness monitors
    ReadinessUpdate(ReadinessStatus),
    ProfileEvidence(Box<ProfileEvidenceRecord>),
    // Diagnostics commands
    DiagnosticReady(mpsc::UnboundedSender<DiagnosticCommand>),
    ClearDtcsComplete(Option<ModuleId>),
    ClearDtcsError(String),
    FreezeFrameResult(crate::domain::FreezeFrameSnapshot),
    FreezeFrameError(String, String),
    ActiveTestResult(GmActiveTestResult),
    // Raw protocol capture
    CaptureReady {
        handle: CaptureHandle,
        tx: mpsc::UnboundedSender<CaptureCommand>,
        baud_rate: Option<u32>,
    },
    RawCaptureStarted,
    RawCaptureStopped(PathBuf),
    RawCaptureError(String),
}

impl Message {
    /// Convert a ScanEvent into a Message.
    pub fn from_scan_event(event: ScanEvent) -> Self {
        match event {
            ScanEvent::DeviceFound(dev) => Message::DeviceFound(dev),
            ScanEvent::ScanComplete => Message::ScanComplete,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    Idle,
    Scanning,
    Picking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashboardLayout {
    Compact,
    Full,
}

#[derive(Debug, Clone)]
pub struct PopupState {
    pub title: String,
    pub body: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum ClearDtcConfirm {
    /// Popup asking "Clear all DTCs?"
    BroadcastPopup,
    /// Two-key: waiting for second C press within 2 seconds
    ModulePending {
        module_id: ModuleId,
        expires: std::time::Instant,
    },
}

pub struct AppState {
    /// Domain state (vehicle data, analysis, recording, thresholds, etc.)
    pub domain: DomainState,
    // UI-only fields
    pub running: bool,
    pub paused: bool,
    pub layout: DashboardLayout,
    pub focused_panel: Option<usize>,
    pub panel_selections: HashMap<usize, usize>,
    pub popup: Option<PopupState>,
    // Widget-based dashboard
    pub dashboard_config: DashboardConfig,
    pub config_path: Option<PathBuf>,
    pub focused_widget: Option<usize>,
    pub widget_selections: HashMap<usize, usize>,
    pub edit_mode: Option<EditModeState>,
    // Session picker
    pub show_session_picker: bool,
    pub session_picker_selected: usize,
    // Device scanning
    pub scan_mode: ScanMode,
    pub scan_devices: Vec<DiscoveredDevice>,
    pub scan_selected: usize,
    pub pending_connect: Option<DeviceKind>,
    pub scan_requested: bool,
    // Debug log viewer
    pub show_debug_log: bool,
    pub debug_log_scroll: usize,
    // AI analysis
    pub ai_config: Option<AiConfig>,
    pub ai_insights: Option<AiInsights>,
    pub ai_analyzing: bool,
    pub ai_scroll: usize,
    pub show_ai_insights: bool,
    // Raw protocol capture
    pub capture_handle: Option<CaptureHandle>,
    pub capture_tx: Option<mpsc::UnboundedSender<CaptureCommand>>,
    // Connection metadata for raw capture
    pub serial_baud_rate: Option<u32>,
    // Diagnostics command channel
    pub diagnostic_tx: Option<mpsc::UnboundedSender<DiagnosticCommand>>,
    pub profile_state: Option<ProfileStateSnapshot>,
    // Clear DTC confirmation state
    pub clear_dtc_confirm: Option<ClearDtcConfirm>,
    fault_vin: Option<String>,
    faults: Vec<(DiagnosticScanScope, DtcService, Dtc)>,
}

impl AppState {
    pub fn new(poll_ms: u64) -> Self {
        Self {
            domain: DomainState::new(poll_ms),
            running: true,
            paused: false,
            layout: DashboardLayout::Full,
            focused_panel: None,
            panel_selections: HashMap::new(),
            popup: None,
            dashboard_config: DashboardConfig::default(),
            config_path: None,
            focused_widget: None,
            widget_selections: HashMap::new(),
            edit_mode: None,
            show_session_picker: false,
            session_picker_selected: 0,
            scan_mode: ScanMode::Idle,
            scan_devices: Vec::new(),
            scan_selected: 0,
            pending_connect: None,
            scan_requested: false,
            show_debug_log: false,
            debug_log_scroll: 0,
            ai_config: None,
            ai_insights: None,
            ai_analyzing: false,
            ai_scroll: 0,
            show_ai_insights: false,
            capture_handle: None,
            capture_tx: None,
            serial_baud_rate: None,
            diagnostic_tx: None,
            profile_state: None,
            clear_dtc_confirm: None,
            fault_vin: None,
            faults: Vec::new(),
        }
    }

    /// Send a diagnostic command if the channel is available.
    pub fn send_diagnostic(&self, cmd: DiagnosticCommand) -> bool {
        if let Some(ref tx) = self.diagnostic_tx {
            tx.send(cmd).is_ok()
        } else {
            false
        }
    }

    fn merge_fault_scan(&mut self, mut entries: Vec<DiagnosticScanEntry>, dtcs: Vec<Dtc>) {
        let mut incoming = dtcs.into_iter();
        for entry in &entries {
            let count = match entry.result {
                DiagnosticScanResult::Codes(n) | DiagnosticScanResult::Partial(n, _) => n,
                _ => 0,
            };
            if matches!(
                entry.result,
                DiagnosticScanResult::Codes(_) | DiagnosticScanResult::Empty
            ) {
                self.faults.retain(|(scope, service, _)| {
                    scope != &entry.scope || *service != entry.service
                });
            }
            for dtc in incoming.by_ref().take(count) {
                if let Some((_, _, old)) = self.faults.iter_mut().find(|(scope, service, old)| {
                    scope == &entry.scope
                        && *service == entry.service
                        && old.code == dtc.code
                        && old.status == dtc.status
                }) {
                    *old = dtc;
                } else {
                    self.faults.push((entry.scope.clone(), entry.service, dtc));
                }
            }
        }
        // Retained results from a module no longer discovered are unverified.
        for (scope, service, _) in &self.faults {
            if let Some(entry) = entries
                .iter_mut()
                .find(|e| e.scope == *scope && e.service == *service)
            {
                if matches!(entry.result, DiagnosticScanResult::Unsupported(_)) {
                    entry.result = DiagnosticScanResult::Error(
                        "Vehicle rejected a previously supported fault request".into(),
                    );
                }
            } else {
                entries.push(DiagnosticScanEntry {
                    scope: scope.clone(),
                    service: *service,
                    result: DiagnosticScanResult::NoData,
                });
            }
        }
        let mut visible = self.faults.iter().map(|(_, _, dtc)| dtc.clone()).collect();
        obd2_core::session::diagnostics::dedup_dtcs(&mut visible);
        self.domain
            .update(DomainMessage::DiagnosticScanUpdate(entries));
        self.domain.update(DomainMessage::DtcUpdate(visible));
    }

    pub fn update(&mut self, msg: Message) {
        match msg {
            Message::PidUpdate(pid, reading) => {
                self.domain.update(DomainMessage::PidUpdate(pid, reading));
            }
            Message::VoltageUpdate(v) => {
                self.domain.update(DomainMessage::VoltageUpdate(v));
            }
            Message::DtcUpdate(dtcs) => {
                self.domain.update(DomainMessage::DtcUpdate(dtcs));
            }
            Message::FaultIdentity(vin) => {
                if vin.is_none() || self.fault_vin != vin {
                    self.faults.clear();
                    self.domain.stored_dtcs.clear();
                    self.domain.diagnostic_scan.clear();
                    self.domain.diagnostic_scan_updated = None;
                }
                self.fault_vin = vin;
            }
            Message::DiagnosticScanUpdate(entries, dtcs) => self.merge_fault_scan(entries, dtcs),
            Message::ConnectionStatus(state) => {
                if self.domain.freeze_frame_pending
                    && matches!(
                        state,
                        ConnectionState::Disconnected
                            | ConnectionState::Connecting
                            | ConnectionState::Error(_)
                    )
                {
                    if let Some(popup) = &mut self.popup {
                        if popup
                            .body
                            .last()
                            .is_some_and(|line| line == crate::tui::panel::FRAME_LOADING)
                        {
                            popup.body.pop();
                            popup.body.push(
                                "Adapter disconnected during the freeze-frame request.".into(),
                            );
                        }
                    }
                }
                self.domain.update(DomainMessage::ConnectionStatus(state));
            }
            Message::DiscoveryUpdated(discovery) => {
                self.domain
                    .update(DomainMessage::DiscoveryUpdated(discovery));
            }
            Message::AdapterDetected(info) => {
                self.domain.update(DomainMessage::AdapterDetected(info));
            }
            Message::Error(e) => {
                self.domain.update(DomainMessage::Error(e));
            }
            Message::ProfileStateUpdate(snapshot) => {
                tracing::debug!(
                    generation = snapshot.generation,
                    selected = snapshot.selected_profile_id,
                    manual_confirmed = snapshot.manual_confirmed,
                    ?snapshot.vin_confidence,
                    "profile state updated"
                );
                self.profile_state = Some(snapshot);
            }
            Message::IdentityConfidenceWarning(warning) => {
                tracing::warn!("{warning}");
            }
            Message::DeviceFound(dev) => {
                self.scan_devices.push(dev);
                if self.scan_mode == ScanMode::Scanning {
                    self.scan_mode = ScanMode::Picking;
                }
            }
            Message::ScanComplete => {
                if self.scan_mode == ScanMode::Scanning {
                    self.scan_mode = ScanMode::Picking;
                }
            }
            Message::StartConnect(kind) => {
                self.pending_connect = Some(kind);
                self.scan_mode = ScanMode::Idle;
            }
            Message::VinDetected(..) => {
                // Handled in main loop
            }
            Message::NhtsaResult(_, _) => {
                // Handled in main loop
            }
            Message::AiAnalysisComplete(insights) => {
                self.ai_insights = Some(insights);
                self.ai_analyzing = false;
            }
            Message::AiAnalysisError(e) => {
                tracing::warn!("AI analysis error: {}", e);
                self.ai_analyzing = false;
                self.show_ai_insights = false;
            }
            Message::EnhancedPidUpdate {
                did,
                module,
                name,
                value,
                unit,
                confidence,
                evidence,
            } => {
                self.domain.update(DomainMessage::EnhancedPidUpdate {
                    did,
                    module,
                    name,
                    value,
                    unit,
                    confidence,
                    evidence,
                });
            }
            Message::EnhancedPidTarget {
                did,
                module,
                name,
                unit,
                confidence,
                evidence,
            } => {
                self.domain.update(DomainMessage::EnhancedPidTarget {
                    did,
                    module,
                    name,
                    unit,
                    confidence,
                    evidence,
                });
            }
            Message::EnhancedPidError {
                did,
                module,
                name,
                unit,
                error,
                confidence,
                evidence,
            } => {
                self.domain.update(DomainMessage::EnhancedPidError {
                    did,
                    module,
                    name,
                    unit,
                    error,
                    confidence,
                    evidence,
                });
            }
            Message::O2MonitoringUpdate(readings) => {
                self.domain
                    .update(DomainMessage::O2MonitoringUpdate(readings));
            }
            Message::ReadinessUpdate(status) => {
                self.domain.update(DomainMessage::ReadinessUpdate(status));
            }
            Message::ProfileEvidence(record) => {
                self.domain.update(DomainMessage::ProfileEvidence(record));
            }
            Message::DiagnosticReady(tx) => {
                self.diagnostic_tx = Some(tx);
            }
            Message::ClearDtcsComplete(target) => {
                // Acknowledgement does not verify the post-clear fault list.
                let keep = |dtc: &Dtc| {
                    dtc.status == obd2_core::protocol::dtc::DtcStatus::Permanent
                        || target
                            .as_ref()
                            .is_some_and(|module| dtc.source_module.as_ref() != Some(&module.0))
                };
                self.faults.retain(|(_, _, dtc)| keep(dtc));
                self.domain.stored_dtcs.retain(keep);
                self.domain.diagnostic_scan.clear();
                self.domain.diagnostic_scan_updated = None;
                self.clear_dtc_confirm = None;
                tracing::info!("Vehicle acknowledged clear request. Awaiting the next fault scan.");
            }
            Message::ClearDtcsError(e) => {
                self.domain.last_error = Some(format!("Clear DTCs failed: {}", e));
                self.clear_dtc_confirm = None;
                tracing::warn!("Clear DTCs failed: {}", e);
            }
            Message::FreezeFrameResult(snapshot) => {
                if let Some(popup) = self
                    .popup
                    .as_mut()
                    .filter(|p| p.title == snapshot.dtc_code && self.domain.freeze_frame_pending)
                {
                    popup.body.pop();
                    popup.body.push("Freeze-frame readings".into());
                    for (pid, value, unit) in &snapshot.readings {
                        popup
                            .body
                            .push(format!("  {}: {:.1} {}", pid.name(), value, unit));
                    }
                    self.domain.freeze_frame_pending = false;
                    self.domain.freeze_frame_data = Some(snapshot);
                }
            }
            Message::FreezeFrameError(code, e) => {
                if let Some(popup) = self
                    .popup
                    .as_mut()
                    .filter(|p| p.title == code && self.domain.freeze_frame_pending)
                {
                    popup.body.pop();
                    popup.body.push(e.clone());
                    self.domain.freeze_frame_pending = false;
                }
                tracing::debug!("Freeze-frame: {}", e);
            }
            Message::ActiveTestResult(result) => {
                let status = if result.accepted {
                    "accepted"
                } else {
                    "blocked"
                };
                tracing::warn!(
                    "GM active test {status}: {} ({})",
                    result.label,
                    result.detail
                );
                self.domain.last_error = Some(format!(
                    "GM active test {status}: {} - {}",
                    result.label, result.detail
                ));
            }
            Message::Tick => {
                // UI tick -- nothing to do here
            }
            Message::CaptureReady {
                handle,
                tx,
                baud_rate,
            } => {
                self.capture_handle = Some(handle);
                self.capture_tx = Some(tx);
                self.serial_baud_rate = baud_rate;
            }
            Message::RawCaptureStarted => {
                if let Some(ref handle) = self.capture_handle {
                    handle.set_active(true);
                }
                tracing::info!("Raw protocol capture started");
            }
            Message::RawCaptureStopped(path) => {
                if let Some(ref handle) = self.capture_handle {
                    handle.set_active(false);
                }
                let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                tracing::info!(
                    "Raw capture saved: {} ({} bytes)",
                    path.display(),
                    file_size
                );
            }
            Message::RawCaptureError(e) => {
                if let Some(ref handle) = self.capture_handle {
                    handle.set_active(false);
                }
                tracing::warn!("Raw capture error: {}", e);
                self.domain.last_error = Some(format!("Raw capture error: {}", e));
            }
            Message::Quit => {
                self.running = false;
            }
        }
    }
}
