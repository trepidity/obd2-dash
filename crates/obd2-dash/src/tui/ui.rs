use std::borrow::Cow;

use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Gauge, Paragraph, Sparkline},
    Frame,
};

use crate::app::{AppState, DashboardLayout, PopupState, ScanMode};
use crate::debug_log::LogBuffer;
use crate::domain::{ConnectionState, EnhancedReading};
use crate::widget::config::RowHeight;
use crate::widget::edit_mode::EditPhase;
use crate::widget::renderers;
use obd2_core::protocol::dtc::DtcCategory;
use obd2_dash::profiles::{
    builtin_profile, DiagnosticProfile, PairRole, ProfileId, SignalComposition,
    SignalDisplayDefinition, SignalDisplaySource,
};

use crate::recording::RecordingState;

pub fn render(frame: &mut Frame, state: &AppState, log_buffer: &LogBuffer) {
    // Full-screen debug log takeover
    if state.show_debug_log {
        render_debug_log(frame, state, log_buffer);
        return;
    }

    // Full-screen AI insights takeover
    if state.show_ai_insights {
        render_ai_insights(frame, state);
        return;
    }

    match state.layout {
        DashboardLayout::Compact => render_compact(frame, state),
        DashboardLayout::Full => render_full(frame, state),
    }

    // Edit mode overlay (rendered on top of dashboard)
    if let Some(edit) = &state.edit_mode {
        render_edit_overlay(frame, edit);
    }

    // Clear DTC confirmation popup
    if let Some(crate::app::ClearDtcConfirm::BroadcastPopup) = &state.clear_dtc_confirm {
        render_clear_dtc_popup(frame);
    }

    // Popup overlay (rendered last, on top of everything)
    if let Some(popup) = &state.popup {
        render_popup(frame, popup);
    }

    // Session picker overlay
    if state.show_session_picker {
        render_session_picker(frame, state);
    }

    // Device picker overlay
    if state.scan_mode != ScanMode::Idle {
        render_device_picker(frame, state);
    }
}

// ─── Debug log viewer ────────────────────────────────────────────────────────

fn render_debug_log(frame: &mut Frame, state: &AppState, log_buffer: &LogBuffer) {
    let area = frame.area();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Header
            Constraint::Min(1),    // Log body
            Constraint::Length(1), // Footer
        ])
        .split(area);

    // Header
    let entry_count = log_buffer.len();
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " DEBUG LOG ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {} entries", entry_count),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            if state.debug_log_scroll > 0 {
                format!("  [scroll: +{}]", state.debug_log_scroll)
            } else {
                "  [auto-scroll]".to_string()
            },
            Style::default().fg(Color::DarkGray),
        ),
    ]));
    frame.render_widget(header, chunks[0]);

    // Log body
    let body_height = chunks[1].height as usize;
    let lines_data = log_buffer.lines();
    let total = lines_data.len();

    // scroll=0 means bottom (newest), higher values scroll up (older)
    let scroll = state
        .debug_log_scroll
        .min(total.saturating_sub(body_height));
    let end = total.saturating_sub(scroll);
    let start = end.saturating_sub(body_height);

    let visible_lines: Vec<Line> = lines_data[start..end]
        .iter()
        .map(|s| {
            // Color-code by level
            let color = if s.contains(" ERROR ") {
                Color::Red
            } else if s.contains(" WARN ") {
                Color::Yellow
            } else if s.contains("  INFO ") {
                Color::Green
            } else if s.contains(" DEBUG ") {
                Color::Cyan
            } else if s.contains(" TRACE ") {
                Color::DarkGray
            } else {
                Color::White
            };
            Line::from(Span::styled(s.clone(), Style::default().fg(color)))
        })
        .collect();

    let log_para = Paragraph::new(visible_lines);
    frame.render_widget(log_para, chunks[1]);

    // Footer
    let footer = Paragraph::new(Line::from(vec![Span::styled(
        " Up/Down/PgUp/PgDn:scroll  Home:top  End:bottom  l/Esc:close  q:quit ",
        Style::default().fg(Color::DarkGray),
    )]));
    frame.render_widget(footer, chunks[2]);
}

// ─── AI insights overlay ─────────────────────────────────────────────────────

fn render_ai_insights(frame: &mut Frame, state: &AppState) {
    use crate::ai::Severity;

    let area = frame.area();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Header
            Constraint::Min(1),    // Body
            Constraint::Length(1), // Footer
        ])
        .split(area);

    // Header
    if state.ai_analyzing {
        let header = Paragraph::new(Line::from(vec![
            Span::styled(
                " AI VEHICLE ANALYSIS ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  Analyzing... please wait",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        frame.render_widget(header, chunks[0]);

        // Spinner body
        let spinner_text = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "  Sending vehicle data to AI for analysis...",
                Style::default().fg(Color::DarkGray),
            )),
        ]);
        frame.render_widget(spinner_text, chunks[1]);
    } else if let Some(ref insights) = state.ai_insights {
        // Header with provider/model info
        let header = Paragraph::new(Line::from(vec![
            Span::styled(
                " AI VEHICLE ANALYSIS ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {} / {}", insights.provider, insights.model),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format!("  {}", insights.timestamp.format("%Y-%m-%d %H:%M")),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                if state.ai_scroll > 0 {
                    format!("  [scroll: +{}]", state.ai_scroll)
                } else {
                    "  [bottom]".to_string()
                },
                Style::default().fg(Color::DarkGray),
            ),
        ]));
        frame.render_widget(header, chunks[0]);

        // Body: render sections with severity coloring
        let body_height = chunks[1].height as usize;
        let mut all_lines: Vec<Line> = Vec::new();

        if insights.sections.is_empty() {
            // Fall back to raw markdown
            for line in insights.raw_markdown.lines() {
                all_lines.push(Line::from(Span::styled(
                    line.to_string(),
                    Style::default().fg(Color::White),
                )));
            }
        } else {
            for section in &insights.sections {
                let (severity_color, severity_label) = match section.severity {
                    Severity::Critical => (Color::Red, "[CRITICAL]"),
                    Severity::Warning => (Color::Yellow, "[WARNING]"),
                    Severity::Info => (Color::Cyan, "[INFO]"),
                };

                // Section header
                all_lines.push(Line::from(vec![
                    Span::styled(
                        format!(" {} ", severity_label),
                        Style::default()
                            .fg(Color::Black)
                            .bg(severity_color)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" {}", section.title),
                        Style::default()
                            .fg(severity_color)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));

                // Section body
                for line in section.body.lines() {
                    let style = if line.starts_with("- ") || line.starts_with("* ") {
                        Style::default().fg(Color::White)
                    } else if line.starts_with("  ") {
                        Style::default().fg(Color::DarkGray)
                    } else {
                        Style::default().fg(Color::Gray)
                    };
                    all_lines.push(Line::from(Span::styled(format!("  {}", line), style)));
                }

                // Blank line between sections
                all_lines.push(Line::from(""));
            }
        }

        let total = all_lines.len();
        let scroll = state.ai_scroll.min(total.saturating_sub(body_height));
        let end = total.saturating_sub(scroll);
        let start = end.saturating_sub(body_height);

        let visible_lines: Vec<Line> = all_lines[start..end].to_vec();
        let body_para = Paragraph::new(visible_lines);
        frame.render_widget(body_para, chunks[1]);
    }

    // Footer
    let footer = Paragraph::new(Line::from(vec![Span::styled(
        " i/Esc:close  I:re-analyze  Up/Down/PgUp/PgDn:scroll  Home:top  End:bottom  q:quit ",
        Style::default().fg(Color::DarkGray),
    )]));
    frame.render_widget(footer, chunks[2]);
}

// ─── Compact layout (original) ───────────────────────────────────────────────

fn render_compact(frame: &mut Frame, state: &AppState) {
    let area = frame.area();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(3),
            Constraint::Length(1), // bottom margin
        ])
        .split(area);

    render_compact_header(frame, chunks[0], state);
    render_compact_body(frame, chunks[1], state);
    render_footer(frame, chunks[2], state);
}

fn render_compact_header(frame: &mut Frame, area: Rect, state: &AppState) {
    let (status_text, status_color) = connection_style(&state.domain.connection);

    let voltage_text = state
        .domain
        .vehicle
        .battery_voltage
        .map(|v| format!("{v:.1}V"))
        .unwrap_or_else(|| "--.-V".into());

    let vehicle_name = state
        .domain
        .vehicle_info
        .as_ref()
        .map(|v| v.display_name())
        .unwrap_or_else(|| "OBD2 Dashboard".to_string());

    let mut spans = vec![
        Span::styled(
            format!(" {} ", vehicle_name),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("    "),
        Span::styled(status_text, Style::default().fg(status_color)),
        Span::raw("    "),
        Span::styled(voltage_text, Style::default().fg(Color::Yellow)),
    ];

    if let Some(discovery) = &state.domain.discovery {
        spans.push(Span::raw("    "));
        spans.push(Span::styled(
            format!("{:?}", discovery.selected_protocol),
            Style::default().fg(Color::White),
        ));
        if !discovery.visible_ecus.is_empty() {
            spans.push(Span::raw("    "));
            spans.push(Span::styled(
                format!("{} ECU", discovery.visible_ecus.len()),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }

    if let Some(ref info) = state.domain.adapter_info {
        spans.push(Span::raw("    "));
        spans.push(Span::styled(
            format!("{:?}", info.chipset),
            Style::default().fg(Color::White),
        ));
    }

    let header = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );

    frame.render_widget(header, area);
}

fn render_compact_body(frame: &mut Frame, area: Rect, state: &AppState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[0]);

    let bottom_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[1]);

    render_rpm(frame, top_cols[0], state);
    render_speed(frame, top_cols[1], state);
    render_coolant(frame, bottom_cols[0], state);
    render_compact_driving(frame, bottom_cols[1], state);
}

// ─── Full detail layout ──────────────────────────────────────────────────────

fn render_full(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    let config = &state.dashboard_config;

    // Build row height constraints from config
    let mut constraints = vec![Constraint::Length(3)]; // Header
    for row in &config.rows {
        match row.height {
            RowHeight::Fixed(h) => constraints.push(Constraint::Length(h)),
            RowHeight::Min(h) => constraints.push(Constraint::Min(h)),
            RowHeight::Proportional(w) => constraints.push(Constraint::Ratio(w as u32, 10)),
        }
    }
    constraints.push(Constraint::Length(3)); // Footer
    constraints.push(Constraint::Length(1)); // bottom margin

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    render_full_header(frame, chunks[0], state);

    // Render each config row
    let mut flat_idx = 0usize;
    for (row_idx, row) in config.rows.iter().enumerate() {
        let row_area = chunks[1 + row_idx]; // +1 for header

        // Determine focused column within this row
        let focused_col = state.focused_widget.and_then(|fw| {
            let (r, c) = config.flat_to_row_col(fw)?;
            if r == row_idx {
                Some(c)
            } else {
                None
            }
        });

        let percentages = config.row_widget_percentages(row_idx, focused_col);
        let col_constraints: Vec<Constraint> = percentages
            .iter()
            .map(|&p| Constraint::Percentage(p))
            .collect();

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(col_constraints)
            .split(row_area);

        for (col_idx, slot) in row.widgets.iter().enumerate() {
            let is_focused = state.focused_widget == Some(flat_idx);
            let selected = if is_focused {
                state.widget_selections.get(&flat_idx).copied()
            } else {
                None
            };

            if let Some(&col_area) = cols.get(col_idx) {
                renderers::render_widget(frame, col_area, slot.kind, state, is_focused, selected);
            }
            flat_idx += 1;
        }
    }

    // Footer is second-to-last chunk (last is the bottom margin)
    let footer_idx = chunks.len() - 2;
    render_footer(frame, chunks[footer_idx], state);
}

fn render_full_header(frame: &mut Frame, area: Rect, state: &AppState) {
    let voltage_text = state
        .domain
        .vehicle
        .battery_voltage
        .map(|v| format!("{v:.1}V"))
        .unwrap_or_else(|| "--.-V".into());

    let vehicle_name = state
        .domain
        .vehicle_info
        .as_ref()
        .map(|v| v.display_name())
        .unwrap_or_else(|| "OBD2 Dashboard".to_string());

    let vin_short = state
        .domain
        .vehicle_info
        .as_ref()
        .map(|v| {
            if v.vin.len() > 10 {
                format!("{}...", &v.vin[..10])
            } else {
                v.vin.clone()
            }
        })
        .unwrap_or_default();

    let engine_code = state
        .domain
        .vehicle_info
        .as_ref()
        .and_then(|v| v.engine_family_code.as_deref())
        .unwrap_or("");

    let mut spans = vec![Span::styled(
        format!(" {} ", vehicle_name),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )];

    if !vin_short.is_empty() {
        spans.push(Span::styled(
            " | VIN: ",
            Style::default().fg(Color::DarkGray),
        ));
        spans.push(Span::styled(vin_short, Style::default().fg(Color::White)));
    }

    if !engine_code.is_empty() {
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(engine_code, Style::default().fg(Color::White)));
    }

    spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));

    // Show replay status or connection status
    match &state.domain.recording {
        RecordingState::Replaying(controller) => {
            let speed = controller.speed_label();
            spans.push(Span::styled(
                format!("REPLAY {}", speed),
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        RecordingState::Recording { start_instant, .. } => {
            let elapsed = start_instant.elapsed().as_secs();
            spans.push(Span::styled(
                format!("REC {:02}:{:02}", elapsed / 60, elapsed % 60),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ));
        }
        RecordingState::Idle => {
            let (status_text, status_color) = connection_style(&state.domain.connection);
            spans.push(Span::styled(status_text, Style::default().fg(status_color)));
        }
    }

    if let Some(discovery) = &state.domain.discovery {
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("{:?}", discovery.selected_protocol),
            Style::default().fg(Color::White),
        ));
        if !discovery.visible_ecus.is_empty() {
            spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
            spans.push(Span::styled(
                format!("{} ECU", discovery.visible_ecus.len()),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }

    // Raw capture indicator
    if state.capture_handle.as_ref().is_some_and(|h| h.is_active()) {
        spans.push(Span::styled(" ", Style::default()));
        spans.push(Span::styled(
            "RAW",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }

    spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
    spans.push(Span::styled(
        voltage_text,
        Style::default().fg(Color::Yellow),
    ));

    // Show adapter chipset if detected
    if let Some(ref info) = state.domain.adapter_info {
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("{:?}", info.chipset),
            Style::default().fg(Color::White),
        ));
    }

    let header = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );

    frame.render_widget(header, area);
}

pub(crate) fn render_full_gauges_and_engine(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let sub_border = Style::default().fg(Color::DarkGray);

    // RPM gauge+sparkline, Speed gauge+sparkline, then Engine panel
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // RPM gauge
            Constraint::Length(2), // RPM sparkline
            Constraint::Length(3), // Speed gauge
            Constraint::Length(2), // Speed sparkline
            Constraint::Min(1),    // Engine data panel
        ])
        .split(inner);

    // RPM gauge — item 0
    let rpm_val = state.domain.vehicle.rpm.unwrap_or(0.0);
    let rpm_color = threshold_color_for_pid(state, 0x0C, rpm_val, || rpm_color_default(rpm_val));
    let max_rpm = state
        .domain
        .thresholds_cache
        .get(&0x0C)
        .and_then(|t| t.high_critical)
        .map(|c| c * 1.15)
        .unwrap_or(8000.0);

    let rpm_border = if selected_item == Some(0) {
        Style::default().fg(Color::Yellow)
    } else {
        sub_border
    };

    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(" RPM ")
                .borders(Borders::ALL)
                .border_style(rpm_border),
        )
        .gauge_style(Style::default().fg(rpm_color))
        .label(format!("{:.0} rpm", rpm_val))
        .ratio((rpm_val / max_rpm).clamp(0.0, 1.0));
    frame.render_widget(gauge, chunks[0]);

    let rpm_hist: Vec<u64> = state
        .domain
        .vehicle
        .rpm_history
        .readings
        .iter()
        .copied()
        .collect();
    let sparkline = Sparkline::default()
        .block(Block::default().borders(Borders::LEFT | Borders::RIGHT))
        .data(&rpm_hist)
        .max(max_rpm as u64)
        .style(Style::default().fg(rpm_color));
    frame.render_widget(sparkline, chunks[1]);

    // Speed gauge — item 1
    let speed_unit_fallback = if state.domain.uses_us_customary_units() {
        "mph"
    } else {
        "km/h"
    };
    let (speed_val, speed_unit_str) = state
        .domain
        .display_speed()
        .unwrap_or((0.0, speed_unit_fallback));
    let speed_color = threshold_color_for_pid(state, 0x0D, speed_val, || Color::Blue);

    let speed_border = if selected_item == Some(1) {
        Style::default().fg(Color::Yellow)
    } else {
        sub_border
    };

    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(" Speed ")
                .borders(Borders::ALL)
                .border_style(speed_border),
        )
        .gauge_style(Style::default().fg(speed_color))
        .label(format!("{:.0} {}", speed_val, speed_unit_str))
        .ratio((speed_val / 260.0).clamp(0.0, 1.0));
    frame.render_widget(gauge, chunks[2]);

    let speed_hist: Vec<u64> = state
        .domain
        .vehicle
        .speed_history
        .readings
        .iter()
        .copied()
        .collect();
    let sparkline = Sparkline::default()
        .block(Block::default().borders(Borders::LEFT | Borders::RIGHT))
        .data(&speed_hist)
        .max(260)
        .style(Style::default().fg(speed_color));
    frame.render_widget(sparkline, chunks[3]);

    // Engine panel — items 2+ are engine data lines
    let mut lines = Vec::new();
    let engine_item_start = 2; // Items 0=RPM, 1=Speed, 2+=engine lines

    // Load gauge line
    let load_val = state.domain.vehicle.engine_load.unwrap_or(0.0);
    let load_color = threshold_color_for_pid(state, 0x04, load_val, || Color::Magenta);
    lines.push(make_engine_line(
        "Load",
        &format!("{:.1}%", load_val),
        load_color,
        selected_item,
        engine_item_start,
        0,
    ));

    // Throttle
    let throttle_val = state.domain.vehicle.throttle_position.unwrap_or(0.0);
    let throttle_color = threshold_color_for_pid(state, 0x11, throttle_val, || Color::Cyan);
    lines.push(make_engine_line(
        "Thrtl",
        &format!("{:.1}%", throttle_val),
        throttle_color,
        selected_item,
        engine_item_start,
        1,
    ));

    // Conditional engine items
    let mut engine_idx = 2usize;

    // MAP
    if let Some(r) = state.domain.vehicle.intake_map {
        let color = threshold_color_for_pid(state, 0x0B, r, || Color::White);
        let (value, unit) = state.domain.display_pressure_value(r);
        lines.push(make_engine_line(
            "MAP",
            &format!("{:.1} {}", value, unit),
            color,
            selected_item,
            engine_item_start,
            engine_idx,
        ));
        engine_idx += 1;
    }

    // MAF
    if let Some(r) = state.domain.vehicle.maf {
        let color = threshold_color_for_pid(state, 0x10, r, || Color::White);
        let (value, unit) = state.domain.display_mass_air_flow_value(r);
        lines.push(make_engine_line(
            "MAF",
            &format!("{:.1} {}", value, unit),
            color,
            selected_item,
            engine_item_start,
            engine_idx,
        ));
        engine_idx += 1;
    }

    // Fuel pressure
    if let Some(r) = state.domain.vehicle.fuel_pressure {
        let color = threshold_color_for_pid(state, 0x0A, r, || Color::White);
        let (value, unit) = state.domain.display_pressure_value(r);
        lines.push(make_engine_line(
            "Fuel P",
            &format!("{:.1} {}", value, unit),
            color,
            selected_item,
            engine_item_start,
            engine_idx,
        ));
        engine_idx += 1;
    }

    // Boost pressure (derived: MAP - Barometric)
    if let Some(boost) = state.domain.vehicle.boost_pressure {
        let color = if boost > 0.5 {
            Color::Green
        } else {
            Color::DarkGray
        };
        let (value, unit) = state.domain.display_pressure_value(boost);
        lines.push(make_engine_line(
            "Boost",
            &format!("{:.1} {}", value, unit),
            color,
            selected_item,
            engine_item_start,
            engine_idx,
        ));
        engine_idx += 1;
    }

    // Oil pressure
    if let Some(r) = state.domain.vehicle.oil_pressure {
        let color = threshold_color_for_pid(state, 0xFD, r, || {
            if r < 100.0 {
                Color::Red
            } else if r < 150.0 {
                Color::Yellow
            } else {
                Color::Green
            }
        });
        let (value, unit) = state.domain.display_pressure_value(r);
        lines.push(make_engine_line(
            "Oil P",
            &format!("{:.1} {}", value, unit),
            color,
            selected_item,
            engine_item_start,
            engine_idx,
        ));
        let _ = engine_idx; // suppress unused warning
    }

    let engine_block = Paragraph::new(lines).block(
        Block::default()
            .title(" ENGINE ")
            .borders(Borders::ALL)
            .border_style(sub_border),
    );
    frame.render_widget(engine_block, chunks[4]);
}

pub(crate) fn render_full_temperatures(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let mut lines = Vec::new();

    let add_temp = |lines: &mut Vec<Line>,
                    label: &str,
                    reading: &Option<f64>,
                    pid_code: u8,
                    state: &AppState,
                    idx: usize,
                    sel: Option<usize>| {
        let line = if let Some(v) = reading {
            let (val, unit) = state.domain.display_temp_value(*v);
            let color = threshold_color_for_pid(state, pid_code, *v, || temp_color_default(*v));
            make_value_line(label, &format!("{:.1}{}", val, unit), color)
        } else {
            make_value_line(label, "--", Color::DarkGray)
        };
        lines.push(maybe_highlight(line, sel, idx));
    };

    add_temp(
        &mut lines,
        "Coolant",
        &state.domain.vehicle.coolant_temp,
        0x05,
        state,
        0,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Oil",
        &state.domain.vehicle.engine_oil_temp,
        0x5C,
        state,
        1,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Trans",
        &state.domain.vehicle.transmission_temp,
        0xFE,
        state,
        2,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Intake Air",
        &state.domain.vehicle.intake_air_temp,
        0x0F,
        state,
        3,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Ambient",
        &state.domain.vehicle.ambient_air_temp,
        0x46,
        state,
        4,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Cat B1S1",
        &state.domain.vehicle.catalyst_temp_b1s1,
        0x3C,
        state,
        5,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Cat B2S1",
        &state.domain.vehicle.catalyst_temp_b2s1,
        0x3D,
        state,
        6,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Cat B1S2",
        &state.domain.vehicle.catalyst_temp_b1s2,
        0x3E,
        state,
        7,
        selected_item,
    );
    add_temp(
        &mut lines,
        "Cat B2S2",
        &state.domain.vehicle.catalyst_temp_b2s2,
        0x3F,
        state,
        8,
        selected_item,
    );

    let temps = Paragraph::new(lines).block(block);
    frame.render_widget(temps, area);
}

pub(crate) fn render_full_fuel_system(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let mut lines = Vec::new();
    let mut item_idx = 0usize;

    // Fuel tank level — always item 0
    let tank_line = if let Some(r) = state.domain.vehicle.fuel_tank_level {
        let color = threshold_color_for_pid(state, 0x2F, r, || {
            if r < 15.0 {
                Color::Red
            } else if r < 25.0 {
                Color::Yellow
            } else {
                Color::Green
            }
        });
        make_value_line("Tank", &format!("{:.1}%", r), color)
    } else {
        make_value_line("Tank", "--", Color::DarkGray)
    };
    lines.push(maybe_highlight(tank_line, selected_item, item_idx));
    item_idx += 1;

    // Fuel rate — conditional
    if let Some(r) = state.domain.vehicle.engine_fuel_rate {
        let color = threshold_color_for_pid(state, 0x5E, r, || Color::White);
        let (value, unit) = state.domain.display_fuel_rate_value(r);
        let line = make_value_line("Rate", &format!("{:.1} {}", value, unit), color);
        lines.push(maybe_highlight(line, selected_item, item_idx));
        item_idx += 1;
    }

    // Fuel trims
    let trim_line = make_trim_line(
        "STFT B1",
        &state.domain.vehicle.short_fuel_trim_b1,
        0x06,
        state,
    );
    lines.push(maybe_highlight(trim_line, selected_item, item_idx));
    item_idx += 1;

    let trim_line = make_trim_line(
        "LTFT B1",
        &state.domain.vehicle.long_fuel_trim_b1,
        0x07,
        state,
    );
    lines.push(maybe_highlight(trim_line, selected_item, item_idx));
    item_idx += 1;

    let trim_line = make_trim_line(
        "STFT B2",
        &state.domain.vehicle.short_fuel_trim_b2,
        0x08,
        state,
    );
    lines.push(maybe_highlight(trim_line, selected_item, item_idx));
    item_idx += 1;

    let trim_line = make_trim_line(
        "LTFT B2",
        &state.domain.vehicle.long_fuel_trim_b2,
        0x09,
        state,
    );
    lines.push(maybe_highlight(trim_line, selected_item, item_idx));
    let _ = item_idx;

    let fuel = Paragraph::new(lines).block(block);
    frame.render_widget(fuel, area);
}

pub(crate) fn render_full_system_info(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let mut lines = Vec::new();
    let mut item_idx = 0usize;

    // Battery voltage
    if let Some(v) = state.domain.vehicle.battery_voltage {
        let line = make_value_line("Batt Voltage", &format!("{:.1}V", v), Color::Yellow);
        lines.push(maybe_highlight(line, selected_item, item_idx));
        item_idx += 1;
    }

    // Control module voltage
    if let Some(r) = state.domain.vehicle.control_module_voltage {
        let color = threshold_color_for_pid(state, 0x42, r, || Color::Yellow);
        let line = make_value_line("Module Volt", &format!("{:.1}V", r), color);
        lines.push(maybe_highlight(line, selected_item, item_idx));
        item_idx += 1;
    }

    // Barometric
    let (baro_text, baro_color) = match state.domain.vehicle.barometric_pressure {
        Some(r) => {
            let color = threshold_color_for_pid(state, 0x33, r, || Color::White);
            let (value, unit) = state.domain.display_pressure_value(r);
            (format!("{:.1} {}", value, unit), color)
        }
        None => (
            format!("-- {}", state.domain.display_pressure_value(0.0).1),
            Color::DarkGray,
        ),
    };
    let line = make_value_line("Barometric", &baro_text, baro_color);
    lines.push(maybe_highlight(line, selected_item, item_idx));
    item_idx += 1;

    // Blank separator line (not selectable)
    lines.push(Line::from(""));

    // Vehicle details
    if let Some(info) = &state.domain.vehicle_info {
        let line = make_value_line("VIN", &info.vin, Color::White);
        lines.push(maybe_highlight(line, selected_item, item_idx));
        item_idx += 1;

        // Engine description
        let mut engine_parts = Vec::new();
        if let Some(code) = &info.engine_family_code {
            engine_parts.push(code.clone());
        }
        if let Some(disp) = info.displacement_l {
            engine_parts.push(format!("{:.1}L", disp));
        }
        if let Some(cyl) = info.cylinders {
            engine_parts.push(format!("{}cyl", cyl));
        }
        if !engine_parts.is_empty() {
            let line = make_value_line("Engine", &engine_parts.join(" "), Color::White);
            lines.push(maybe_highlight(line, selected_item, item_idx));
            item_idx += 1;
        }

        // Trans / Drive / Fuel
        let mut detail_parts = Vec::new();
        if let Some(t) = &info.transmission_type {
            detail_parts.push(t.clone());
        }
        if let Some(d) = &info.drive_type {
            detail_parts.push(d.clone());
        }
        if let Some(f) = &info.fuel_type {
            detail_parts.push(f.clone());
        }
        if !detail_parts.is_empty() {
            let line = make_value_line("Config", &detail_parts.join("  "), Color::White);
            lines.push(maybe_highlight(line, selected_item, item_idx));
            let _ = item_idx;
        }
    }

    let sys = Paragraph::new(lines).block(block);
    frame.render_widget(sys, area);
}

pub(crate) fn render_full_dtcs(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let dtcs = &state.domain.stored_dtcs;

    let mut lines: Vec<Line> = Vec::new();

    let entries = &state.domain.diagnostic_scan;
    if entries.is_empty() && !state.domain.recording.is_replaying() {
        lines.push(Line::from(Span::styled(
            " Waiting for vehicle fault scan",
            Style::default().fg(Color::DarkGray),
        )));
    } else if !entries.is_empty() && !crate::domain::dtc_scan_complete(entries) {
        lines.push(Line::from(Span::styled(
            " Incomplete scan. Check scan details. Codes may be from an earlier read.",
            Style::default().fg(Color::Yellow),
        )));
    } else if dtcs.is_empty() {
        lines.push(Line::from(Span::styled(
            " No diagnostic codes",
            Style::default().fg(Color::Green),
        )));
    }
    {
        for (i, dtc) in dtcs.iter().enumerate() {
            let color = dtc_color(dtc);
            let severity_tag = dtc
                .severity
                .as_ref()
                .map(|s| format!("[{:?}] ", s))
                .unwrap_or_default();
            let line = Line::from(vec![
                Span::styled(
                    format!(" {:<6}", dtc.code),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(severity_tag, Style::default().fg(Color::DarkGray)),
                Span::styled(
                    dtc.description.as_deref().unwrap_or("").to_string(),
                    Style::default().fg(color),
                ),
            ]);
            lines.push(maybe_highlight(line, selected_item, i));
        }
    }

    let panel = Paragraph::new(lines).block(block);
    frame.render_widget(panel, area);
}

pub(crate) fn render_full_fuel_economy(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Split horizontally: 45% gold | 55% advanced
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(inner);

    render_gold_side(frame, cols[0], state, selected_item);
    render_advanced_side(frame, cols[1], state, selected_item);
}

fn render_gold_side(frame: &mut Frame, area: Rect, state: &AppState, selected_item: Option<usize>) {
    let fe = &state.domain.fuel_economy;

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4), // Data lines
            Constraint::Min(2),    // Sparkline
        ])
        .split(area);

    // Data lines
    let mut lines = Vec::new();

    let source_label = fe
        .gold
        .as_ref()
        .map(|g| g.source.label())
        .unwrap_or("Waiting...");
    let source_line = Line::from(vec![
        Span::styled(" Source:  ", Style::default().fg(Color::DarkGray)),
        Span::styled(source_label, Style::default().fg(Color::White)),
    ]);
    lines.push(maybe_highlight(source_line, selected_item, 0));

    let instant_mpg = fe.gold.as_ref().map(|g| g.instant_mpg).unwrap_or(0.0);
    let instant_color = mpg_color(instant_mpg);
    let instant_line = Line::from(vec![
        Span::styled(" Instant: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{:.1} MPG", instant_mpg),
            Style::default()
                .fg(instant_color)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    lines.push(maybe_highlight(instant_line, selected_item, 1));

    let avg_mpg = fe.gold.as_ref().map(|g| g.avg_mpg).unwrap_or(0.0);
    let avg_line = Line::from(vec![
        Span::styled(" Average: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{:.1} MPG", avg_mpg),
            Style::default().fg(mpg_color(avg_mpg)),
        ),
    ]);
    lines.push(maybe_highlight(avg_line, selected_item, 2));

    let rate = fe.gold.as_ref().map(|g| g.fuel_rate_lph).unwrap_or(0.0);
    let (rate_display, rate_unit) = state.domain.display_fuel_rate_value(rate);
    let rate_line = Line::from(vec![
        Span::styled(" Rate:    ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{:.1} {}", rate_display, rate_unit),
            Style::default().fg(Color::White),
        ),
    ]);
    lines.push(maybe_highlight(rate_line, selected_item, 3));

    let gold_block = Block::default()
        .title(" ECU (Gold Standard) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Yellow));

    let data_para = Paragraph::new(lines).block(gold_block);
    frame.render_widget(data_para, rows[0]);

    // Sparkline
    let hist: Vec<u64> = fe.gold_mpg_history.iter().copied().collect();
    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                .border_style(Style::default().fg(Color::DarkGray)),
        )
        .data(&hist)
        .max(600) // 60 MPG × 10
        .style(Style::default().fg(Color::Yellow));
    frame.render_widget(sparkline, rows[1]);
}

fn render_advanced_side(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    selected_item: Option<usize>,
) {
    let fe = &state.domain.fuel_economy;

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4), // Data lines
            Constraint::Min(2),    // Sparkline + corrections
        ])
        .split(area);

    // Data lines
    let mut lines = Vec::new();

    let method_line = Line::from(vec![
        Span::styled(" Method:  ", Style::default().fg(Color::DarkGray)),
        Span::styled("Speed-Density", Style::default().fg(Color::White)),
    ]);
    lines.push(maybe_highlight(method_line, selected_item, 4));

    let instant_mpg = fe.advanced.as_ref().map(|a| a.instant_mpg).unwrap_or(0.0);
    let instant_color = mpg_color(instant_mpg);
    let instant_line = Line::from(vec![
        Span::styled(" Instant: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{:.1} MPG", instant_mpg),
            Style::default()
                .fg(instant_color)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    lines.push(maybe_highlight(instant_line, selected_item, 5));

    let avg_mpg = fe.advanced.as_ref().map(|a| a.avg_mpg).unwrap_or(0.0);
    let avg_line = Line::from(vec![
        Span::styled(" Average: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{:.1} MPG", avg_mpg),
            Style::default().fg(mpg_color(avg_mpg)),
        ),
    ]);
    lines.push(maybe_highlight(avg_line, selected_item, 6));

    let rate = fe
        .advanced
        .as_ref()
        .map(|a| a.corrected_fuel_rate_lph)
        .unwrap_or(0.0);
    let base_rate = fe
        .advanced
        .as_ref()
        .map(|a| a.base_fuel_rate_lph)
        .unwrap_or(0.0);
    let (rate_display, rate_unit) = state.domain.display_fuel_rate_value(rate);
    let (base_rate_display, _) = state.domain.display_fuel_rate_value(base_rate);
    let rate_line = Line::from(vec![
        Span::styled(" Rate:    ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{:.1} {}", rate_display, rate_unit),
            Style::default().fg(Color::White),
        ),
        Span::styled(
            format!(" (base {:.1})", base_rate_display),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    lines.push(maybe_highlight(rate_line, selected_item, 7));

    let adv_block = Block::default()
        .title(" Calculated (Advanced) ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));

    let data_para = Paragraph::new(lines).block(adv_block);
    frame.render_widget(data_para, rows[0]);

    // Bottom area: sparkline on left, corrections on right
    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[1]);

    // Sparkline
    let hist: Vec<u64> = fe.advanced_mpg_history.iter().copied().collect();
    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                .border_style(Style::default().fg(Color::DarkGray)),
        )
        .data(&hist)
        .max(600)
        .style(Style::default().fg(Color::Cyan));
    frame.render_widget(sparkline, bottom[0]);

    // Correction factors
    let corrections = fe.advanced.as_ref().map(|a| &a.corrections);
    let mut corr_lines = Vec::new();

    let cold = corrections.map(|c| c.cold_engine).unwrap_or(1.0);
    let alt = corrections.map(|c| c.altitude).unwrap_or(1.0);
    corr_lines.push(Line::from(vec![
        correction_span("Cold", cold),
        Span::raw("  "),
        correction_span("Alt", alt),
    ]));

    let air = corrections.map(|c| c.air_density).unwrap_or(1.0);
    let trims = corrections.map(|c| c.fuel_trims).unwrap_or(1.0);
    corr_lines.push(Line::from(vec![
        correction_span("Air", air),
        Span::raw("  "),
        correction_span("Trm", trims),
    ]));

    let cat = corrections.map(|c| c.catalyst_warmup).unwrap_or(1.0);
    let trans = corrections.map(|c| c.throttle_transient).unwrap_or(1.0);
    corr_lines.push(Line::from(vec![
        correction_span("Cat", cat),
        Span::raw("  "),
        correction_span("Thr", trans),
    ]));

    let wot = corrections.map(|c| c.high_load_wot).unwrap_or(1.0);
    let total = corrections.map(|c| c.total()).unwrap_or(1.0);
    corr_lines.push(Line::from(vec![
        correction_span("WOT", wot),
        Span::raw("  "),
        Span::styled(
            format!("TOT {:.2}", total),
            Style::default()
                .fg(correction_color(total))
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let corr_block = Block::default()
        .title(" Corrections ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));

    let corr_para = Paragraph::new(corr_lines).block(corr_block);
    frame.render_widget(corr_para, bottom[1]);
}

fn correction_span<'a>(label: &str, value: f64) -> Span<'a> {
    let color = correction_color(value);
    Span::styled(
        format!("{} {:.2}", label, value),
        Style::default().fg(color),
    )
}

fn correction_color(value: f64) -> Color {
    let deviation = (value - 1.0).abs();
    if deviation < 0.01 {
        Color::Green
    } else if deviation < 0.05 {
        Color::Yellow
    } else {
        Color::Red
    }
}

fn mpg_color(mpg: f64) -> Color {
    if mpg < 0.1 {
        Color::DarkGray
    } else if mpg < 15.0 {
        Color::Red
    } else if mpg < 25.0 {
        Color::Yellow
    } else {
        Color::Green
    }
}

/// Choose a color for a DTC based on its code pattern.
fn dtc_color(dtc: &obd2_core::protocol::dtc::Dtc) -> Color {
    use obd2_core::protocol::dtc::Severity;
    // Use spec-provided severity when available
    if let Some(ref severity) = dtc.severity {
        return match severity {
            Severity::Critical | Severity::High => Color::Red,
            Severity::Medium => Color::Yellow,
            Severity::Low | Severity::Info => Color::Cyan,
        };
    }
    // Fallback: infer from category/code
    match dtc.category {
        DtcCategory::Powertrain => {
            if dtc.code.starts_with("P03") || dtc.code.starts_with("P07") {
                Color::Red
            } else {
                Color::Yellow
            }
        }
        _ => Color::Red,
    }
}

// ─── Edit mode overlay ──────────────────────────────────────────────────────

fn render_edit_overlay(frame: &mut Frame, edit: &crate::widget::edit_mode::EditModeState) {
    use crate::widget::edit_mode::EditModeState;

    let area = centered_rect(60, 60, frame.area());
    frame.render_widget(Clear, area);

    match &edit.phase {
        EditPhase::Browse => {
            let block = Block::default()
                .title(" EDIT MODE - Browse ")
                .borders(Borders::ALL)
                .border_type(BorderType::Double)
                .border_style(Style::default().fg(Color::Yellow));

            let mut lines = vec![
                Line::from(Span::styled(
                    format!(
                        " Widget {} of {}",
                        edit.cursor + 1,
                        edit.working_config.widget_count()
                    ),
                    Style::default().fg(Color::White),
                )),
                Line::from(""),
            ];

            // Show current widget list with cursor
            let mut flat = 0usize;
            for (row_idx, row) in edit.working_config.rows.iter().enumerate() {
                lines.push(Line::from(Span::styled(
                    format!(" Row {}:", row_idx + 1),
                    Style::default().fg(Color::DarkGray),
                )));
                for slot in &row.widgets {
                    let marker = if flat == edit.cursor { "> " } else { "  " };
                    let style = if flat == edit.cursor {
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    lines.push(Line::from(Span::styled(
                        format!(" {}{:?} ({:?})", marker, slot.kind, slot.size),
                        style,
                    )));
                    flat += 1;
                }
            }

            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                " a:add  x:delete  s:save  Esc:cancel  \u{2191}\u{2193}:navigate",
                Style::default().fg(Color::DarkGray),
            )));

            let para = Paragraph::new(lines).block(block);
            frame.render_widget(para, area);
        }
        EditPhase::CategoryPicker { selected } => {
            let block = Block::default()
                .title(" SELECT CATEGORY ")
                .borders(Borders::ALL)
                .border_type(BorderType::Double)
                .border_style(Style::default().fg(Color::Cyan));

            let items = EditModeState::category_items();
            let lines: Vec<Line> = items
                .iter()
                .enumerate()
                .map(|(i, (title, desc))| {
                    let marker = if i == *selected { "> " } else { "  " };
                    let style = if i == *selected {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    Line::from(vec![
                        Span::styled(format!(" {}{}", marker, title), style),
                        Span::styled(format!("  {}", desc), Style::default().fg(Color::DarkGray)),
                    ])
                })
                .collect();

            let mut all_lines = lines;
            all_lines.push(Line::from(""));
            all_lines.push(Line::from(Span::styled(
                " Enter:select  Esc:back",
                Style::default().fg(Color::DarkGray),
            )));

            let para = Paragraph::new(all_lines).block(block);
            frame.render_widget(para, area);
        }
        EditPhase::WidgetPicker { category, selected } => {
            let block = Block::default()
                .title(format!(" SELECT WIDGET - {} ", category.title()))
                .borders(Borders::ALL)
                .border_type(BorderType::Double)
                .border_style(Style::default().fg(Color::Cyan));

            let items = EditModeState::widget_items(*category);
            let lines: Vec<Line> = items
                .iter()
                .enumerate()
                .map(|(i, (title, desc))| {
                    let marker = if i == *selected { "> " } else { "  " };
                    let style = if i == *selected {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    Line::from(vec![
                        Span::styled(format!(" {}{}", marker, title), style),
                        Span::styled(format!("  {}", desc), Style::default().fg(Color::DarkGray)),
                    ])
                })
                .collect();

            let mut all_lines = lines;
            all_lines.push(Line::from(""));
            all_lines.push(Line::from(Span::styled(
                " Enter:select  Esc:back",
                Style::default().fg(Color::DarkGray),
            )));

            let para = Paragraph::new(all_lines).block(block);
            frame.render_widget(para, area);
        }
        EditPhase::SizePicker { kind, selected } => {
            let block = Block::default()
                .title(format!(" SELECT SIZE - {:?} ", kind))
                .borders(Borders::ALL)
                .border_type(BorderType::Double)
                .border_style(Style::default().fg(Color::Cyan));

            let options = [
                ("Half", "Takes roughly half the row width"),
                ("Full", "Takes the full row width"),
            ];
            let lines: Vec<Line> = options
                .iter()
                .enumerate()
                .map(|(i, (title, desc))| {
                    let marker = if i == *selected { "> " } else { "  " };
                    let style = if i == *selected {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::White)
                    };
                    Line::from(vec![
                        Span::styled(format!(" {}{}", marker, title), style),
                        Span::styled(format!("  {}", desc), Style::default().fg(Color::DarkGray)),
                    ])
                })
                .collect();

            let mut all_lines = lines;
            all_lines.push(Line::from(""));
            all_lines.push(Line::from(Span::styled(
                " Enter:select  Esc:back",
                Style::default().fg(Color::DarkGray),
            )));

            let para = Paragraph::new(all_lines).block(block);
            frame.render_widget(para, area);
        }
    }
}

// ─── Session picker overlay ─────────────────────────────────────────────────

fn render_session_picker(frame: &mut Frame, state: &AppState) {
    let area = centered_rect(75, 60, frame.area());
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(" SELECT RECORDING ")
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Magenta));

    // We need the storage manager to get sessions, but we can access it via state
    // For now, show a placeholder — the actual data comes from state.storage_manager
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = Vec::new();
    lines.push(Line::from(vec![Span::styled(
        format!(" {:<24}{:<20}{:<10}", "Date/Time", "Vehicle", "Duration"),
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )]));
    lines.push(Line::from(Span::styled(
        " ".to_string() + &"-".repeat(54),
        Style::default().fg(Color::DarkGray),
    )));

    // Sessions are loaded from storage manager in main.rs and passed to state
    // Here we just render what's available
    if let Some(ref storage) = state.domain.storage_manager {
        let sessions = storage.index.sessions_sorted();
        if sessions.is_empty() {
            lines.push(Line::from(Span::styled(
                " No recorded sessions",
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            for (i, session) in sessions.iter().enumerate() {
                let marker = if i == state.session_picker_selected {
                    ">"
                } else {
                    " "
                };
                let style = if i == state.session_picker_selected {
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::White)
                };
                let vehicle = session.vehicle_name.as_deref().unwrap_or("Unknown");
                let time_str = session
                    .start_time
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string();
                let dur = session.duration_display();
                lines.push(Line::from(Span::styled(
                    format!("{}{:<24}{:<20}{}", marker, time_str, vehicle, dur),
                    style,
                )));
            }
        }

        let stats = storage.storage_stats();
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(
                " Total: {} sessions, {}",
                stats.session_count,
                stats.total_display()
            ),
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            " Storage manager not initialized",
            Style::default().fg(Color::DarkGray),
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " Enter:play  d:delete  Esc:cancel",
        Style::default().fg(Color::DarkGray),
    )));

    let para = Paragraph::new(lines);
    frame.render_widget(para, inner);
}

// ─── Device picker overlay ───────────────────────────────────────────────────

fn render_device_picker(frame: &mut Frame, state: &AppState) {
    let area = centered_rect(60, 50, frame.area());
    frame.render_widget(Clear, area);

    let title = match state.scan_mode {
        ScanMode::Scanning => " SCANNING... ",
        ScanMode::Picking => " SELECT DEVICE ",
        ScanMode::Idle => return,
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Cyan));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = Vec::new();

    // Column header
    lines.push(Line::from(vec![Span::styled(
        format!(" {:<30} {:<10}", "Device", "Type"),
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )]));
    lines.push(Line::from(Span::styled(
        " ".to_string() + &"-".repeat(42),
        Style::default().fg(Color::DarkGray),
    )));

    if state.scan_devices.is_empty() {
        let hint = if state.scan_mode == ScanMode::Scanning {
            "Searching..."
        } else {
            "No devices found"
        };
        lines.push(Line::from(Span::styled(
            format!(" {}", hint),
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (i, dev) in state.scan_devices.iter().enumerate() {
            let marker = if i == state.scan_selected { ">" } else { " " };
            let type_label = match &dev.kind {
                crate::scanner::DeviceKind::Serial { .. } => "Serial",
                crate::scanner::DeviceKind::Ble { .. } => "BLE",
            };
            let style = if i == state.scan_selected {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };
            lines.push(Line::from(Span::styled(
                format!("{}{:<30} {:<10}", marker, dev.display_name, type_label),
                style,
            )));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " Enter:connect  Esc:cancel",
        Style::default().fg(Color::DarkGray),
    )));

    let para = Paragraph::new(lines);
    frame.render_widget(para, inner);
}

fn render_clear_dtc_popup(frame: &mut Frame) {
    let area = centered_rect(50, 30, frame.area());
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(" CLEAR ALL DTCs ")
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Red));

    let text = vec![
        Line::from(""),
        Line::from("  This will clear all stored DTCs and"),
        Line::from("  reset readiness monitors."),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(": confirm  |  "),
            Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(": cancel"),
        ]),
    ];

    let paragraph = Paragraph::new(text).block(block);
    frame.render_widget(paragraph, area);
}

// ─── Popup overlay ──────────────────────────────────────────────────────────

fn render_popup(frame: &mut Frame, popup: &PopupState) {
    let area = centered_rect(70, 75, frame.area());
    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(format!(" {} ", popup.title))
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Yellow));

    let text: Vec<Line> = popup.body.iter().map(|s| Line::from(s.as_str())).collect();

    let paragraph = Paragraph::new(text).block(block);
    frame.render_widget(paragraph, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

// ─── Shared widget helpers ───────────────────────────────────────────────────

fn render_rpm(frame: &mut Frame, area: Rect, state: &AppState) {
    let rpm_val = state.domain.vehicle.rpm.unwrap_or(0.0);

    let color = threshold_color_for_pid(state, 0x0C, rpm_val, || rpm_color_default(rpm_val));

    let max_rpm = state
        .domain
        .thresholds_cache
        .get(&0x0C)
        .and_then(|t| t.high_critical)
        .map(|c| c * 1.15)
        .unwrap_or(8000.0);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(2)])
        .split(area);

    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(" Engine RPM ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        )
        .gauge_style(Style::default().fg(color))
        .label(format!("{:.0} rpm", rpm_val))
        .ratio((rpm_val / max_rpm).clamp(0.0, 1.0));

    frame.render_widget(gauge, chunks[0]);

    let history: Vec<u64> = state
        .domain
        .vehicle
        .rpm_history
        .readings
        .iter()
        .copied()
        .collect();
    let sparkline = Sparkline::default()
        .block(Block::default().borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM))
        .data(&history)
        .max(max_rpm as u64)
        .style(Style::default().fg(color));

    frame.render_widget(sparkline, chunks[1]);
}

fn render_speed(frame: &mut Frame, area: Rect, state: &AppState) {
    let speed_unit_fallback = if state.domain.uses_us_customary_units() {
        "mph"
    } else {
        "km/h"
    };
    let (speed_val, speed_unit) = state
        .domain
        .display_speed()
        .unwrap_or((0.0, speed_unit_fallback));

    let color = threshold_color_for_pid(state, 0x0D, speed_val, || Color::Blue);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(2)])
        .split(area);

    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(" Vehicle Speed ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        )
        .gauge_style(Style::default().fg(color))
        .label(format!("{:.0} {}", speed_val, speed_unit))
        .ratio((speed_val / 260.0).clamp(0.0, 1.0));

    frame.render_widget(gauge, chunks[0]);

    let history: Vec<u64> = state
        .domain
        .vehicle
        .speed_history
        .readings
        .iter()
        .copied()
        .collect();
    let sparkline = Sparkline::default()
        .block(Block::default().borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM))
        .data(&history)
        .max(260)
        .style(Style::default().fg(color));

    frame.render_widget(sparkline, chunks[1]);
}

fn render_coolant(frame: &mut Frame, area: Rect, state: &AppState) {
    let temp_unit_fallback = state.domain.display_temp_value(0.0).1;
    let (temp_val, temp_unit) = state
        .domain
        .display_temp()
        .unwrap_or((0.0, temp_unit_fallback));

    let raw_celsius = state.domain.vehicle.coolant_temp.unwrap_or(0.0);
    let color =
        threshold_color_for_pid(state, 0x05, raw_celsius, || temp_color_default(raw_celsius));

    let text = format!("{:.0}{}", temp_val, temp_unit);
    let paragraph = Paragraph::new(Line::from(vec![Span::styled(
        text,
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )]))
    .alignment(Alignment::Center)
    .block(
        Block::default()
            .title(" Coolant Temp ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );

    frame.render_widget(paragraph, area);
}

fn render_compact_driving(frame: &mut Frame, area: Rect, state: &AppState) {
    let block = Block::default()
        .title(" Driving Behavior ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let driving = &state.domain.driving;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Smoothness gauge
            Constraint::Min(2),    // Accel sparkline
            Constraint::Length(1), // Current accel value
            Constraint::Length(1), // Event counters
        ])
        .split(inner);

    // Smoothness gauge
    let score = driving.smoothness_score;
    let gauge_color = if score >= 80.0 {
        Color::Green
    } else if score >= 50.0 {
        Color::Yellow
    } else {
        Color::Red
    };

    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(format!(" Smoothness: {} ", driving.smoothness_label()))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray)),
        )
        .gauge_style(Style::default().fg(gauge_color))
        .label(format!("{:.0}", score))
        .ratio((score / 100.0).clamp(0.0, 1.0));
    frame.render_widget(gauge, chunks[0]);

    // Acceleration sparkline
    let hist = driving.accel_display_history();
    let sparkline = Sparkline::default()
        .block(Block::default().borders(Borders::LEFT | Borders::RIGHT))
        .data(&hist)
        .max(500)
        .style(Style::default().fg(Color::Cyan));
    frame.render_widget(sparkline, chunks[1]);

    // Current acceleration
    let accel = driving.current_accel;
    let accel_color = if accel.abs() < 1.0 {
        Color::Green
    } else if accel.abs() < 2.0 {
        Color::Yellow
    } else {
        Color::Red
    };
    let sign = if accel >= 0.0 { "+" } else { "" };
    let accel_line = Paragraph::new(Line::from(vec![
        Span::styled(" Accel: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{}{:.1} m/s\u{00B2}", sign, accel),
            Style::default()
                .fg(accel_color)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    frame.render_widget(accel_line, chunks[2]);

    // Event counters
    let events_line = Paragraph::new(Line::from(vec![
        Span::styled(" Brakes: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{}", driving.hard_brake_count),
            Style::default().fg(if driving.hard_brake_count > 0 {
                Color::Red
            } else {
                Color::Green
            }),
        ),
        Span::styled("  Jackrabbits: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{}", driving.jackrabbit_count),
            Style::default().fg(if driving.jackrabbit_count > 0 {
                Color::Yellow
            } else {
                Color::Green
            }),
        ),
    ]));
    frame.render_widget(events_line, chunks[3]);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut lines = Vec::new();

    // Replay progress bar
    if let RecordingState::Replaying(controller) = &state.domain.recording {
        let progress = controller.progress_text();
        let pause_label = if controller.paused {
            "Space:resume"
        } else {
            "Space:pause"
        };
        let replay_line = Line::from(vec![
            Span::styled(" ", Style::default()),
            Span::styled(
                format!(
                    "{} | [/]:seek | {}  | s:speed | Esc:stop",
                    progress, pause_label
                ),
                Style::default().fg(Color::Magenta),
            ),
        ]);
        lines.push(replay_line);
    }

    // Status line — varies by mode
    let paused = if state.paused { " | PAUSED" } else { "" };

    let layout_toggle = match state.layout {
        DashboardLayout::Compact => "f: full",
        DashboardLayout::Full => "f: compact",
    };

    // Build help text based on current mode
    let help_text = if state.edit_mode.is_some() {
        "EDIT: a:add x:del s:save Esc:cancel \u{2190}\u{2191}\u{2192}\u{2193}:nav".to_string()
    } else if state.domain.recording.is_replaying() {
        format!(
            "Poll: {}ms{} | {}",
            state.domain.poll_interval_ms, paused, layout_toggle
        )
    } else {
        let rec_hint = if state.domain.recording.is_recording() {
            " | r:stop rec"
        } else {
            " | r:rec R:replay"
        };
        let cap_hint = if state.capture_handle.as_ref().is_some_and(|h| h.is_active()) {
            " | c:stop raw"
        } else if state.capture_handle.is_some() {
            " | c:raw"
        } else {
            ""
        };
        let edit_hint = if state.layout == DashboardLayout::Full {
            " | e:edit"
        } else {
            ""
        };
        let scan_hint = if state.domain.connection.allows_scan_hint() {
            " | s:scan"
        } else {
            ""
        };
        format!(
            "Poll: {}ms{} | {} | q/p/u/d/+/-/Tab/l:log{}{}{}{}",
            state.domain.poll_interval_ms,
            paused,
            layout_toggle,
            edit_hint,
            rec_hint,
            cap_hint,
            scan_hint
        )
    };

    lines.push(Line::from(Span::styled(
        format!(" {}", help_text),
        Style::default().fg(Color::DarkGray),
    )));

    let footer = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );

    frame.render_widget(footer, area);
}

// ─── Line builders ───────────────────────────────────────────────────────────

fn make_value_line<'a>(label: &str, value: &str, color: Color) -> Line<'a> {
    Line::from(vec![
        Span::styled(
            format!(" {:<12}", label),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(value.to_string(), Style::default().fg(color)),
    ])
}

/// Build a value line for the engine panel that may be highlighted.
fn make_engine_line<'a>(
    label: &str,
    value: &str,
    color: Color,
    selected_item: Option<usize>,
    engine_item_start: usize,
    engine_offset: usize,
) -> Line<'a> {
    let line = make_value_line(label, value, color);
    maybe_highlight(line, selected_item, engine_item_start + engine_offset)
}

fn make_trim_line<'a>(
    label: &str,
    reading: &Option<f64>,
    pid_code: u8,
    state: &AppState,
) -> Line<'a> {
    if let Some(r) = reading {
        let color = threshold_color_for_pid(state, pid_code, *r, || {
            if r.abs() > 10.0 {
                Color::Yellow
            } else {
                Color::Green
            }
        });
        let sign = if *r >= 0.0 { "+" } else { "" };
        Line::from(vec![
            Span::styled(
                format!(" {:<12}", label),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(format!("{}{:.1}%", sign, r), Style::default().fg(color)),
        ])
    } else {
        make_value_line(label, "--", Color::DarkGray)
    }
}

/// Apply REVERSED modifier to a line if its index matches the selected item.
fn maybe_highlight(line: Line<'_>, selected: Option<usize>, item_idx: usize) -> Line<'_> {
    if selected == Some(item_idx) {
        let highlighted_spans: Vec<Span> = line
            .spans
            .into_iter()
            .map(|span| Span::styled(span.content, span.style.add_modifier(Modifier::REVERSED)))
            .collect();
        Line::from(highlighted_spans)
    } else {
        line
    }
}

// ─── Color helpers ───────────────────────────────────────────────────────────

fn connection_style(conn: &ConnectionState) -> (&'static str, Color) {
    match conn {
        ConnectionState::Connected => ("Connected", Color::Green),
        ConnectionState::Connecting => ("Connecting...", Color::Yellow),
        ConnectionState::AdapterPresent => ("Adapter Present", Color::Cyan),
        ConnectionState::AdapterInitialized => ("Adapter Ready", Color::Cyan),
        ConnectionState::ProtocolNegotiating => ("Negotiating...", Color::Yellow),
        ConnectionState::IgnitionOff => ("Ignition Off", Color::Yellow),
        ConnectionState::UnsupportedProtocol => ("Unsupported Protocol", Color::Red),
        ConnectionState::Disconnected => ("Disconnected (s:scan)", Color::DarkGray),
        ConnectionState::Error(_) => ("Error (s:scan)", Color::Red),
    }
}

/// Determine gauge color for a PID based on its resolved threshold.
pub(crate) fn threshold_color_for_pid(
    state: &AppState,
    pid_code: u8,
    value: f64,
    default_color: impl FnOnce() -> Color,
) -> Color {
    if pid_code == 0x0C && value < 300.0 && state.domain.vehicle.speed.unwrap_or(0.0).abs() < 0.5 {
        return default_color();
    }

    if let Some(threshold) = state.domain.thresholds_cache.get(&pid_code) {
        if let Some(hc) = threshold.high_critical {
            if value > hc {
                return Color::Red;
            }
        }
        if let Some(lc) = threshold.low_critical {
            if value < lc {
                return Color::Red;
            }
        }
        if let Some(hw) = threshold.high_warning {
            if value > hw {
                return Color::Yellow;
            }
        }
        if let Some(lw) = threshold.low_warning {
            if value < lw {
                return Color::Yellow;
            }
        }
        Color::Green
    } else {
        default_color()
    }
}

/// Default RPM color when no thresholds are loaded.
pub(crate) fn rpm_color_default(rpm: f64) -> Color {
    if rpm < 3000.0 {
        Color::Green
    } else if rpm < 5500.0 {
        Color::Yellow
    } else {
        Color::Red
    }
}

/// Default temperature color when no thresholds are loaded.
pub(crate) fn temp_color_default(celsius: f64) -> Color {
    if celsius < 60.0 {
        Color::Blue
    } else if celsius <= 105.0 {
        Color::Green
    } else {
        Color::Red
    }
}

// ─── Enhanced PIDs panel ─────────────────────────────────────────────────────

pub(crate) fn render_full_enhanced(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let readings = &state.domain.enhanced_readings;

    let mut lines: Vec<Line> = Vec::new();

    if readings.is_empty() {
        lines.push(Line::from(Span::styled(
            " No enhanced PIDs available",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let profile = selected_profile(state);
        let has_fuel_rail_summary = append_fuel_rail_summary(&mut lines, readings, state, profile);
        let has_vgt_summary = append_vgt_summary(&mut lines, readings, state, profile);
        let has_injector_summary =
            append_injector_balance_summary(&mut lines, readings, area.width, profile);

        for (i, r) in readings.iter().enumerate() {
            if summarized_enhanced_reading(
                profile,
                r,
                has_fuel_rail_summary,
                has_vgt_summary,
                has_injector_summary,
            ) {
                continue;
            }
            let (value, value_style) = enhanced_value_text(r, state);
            let line = Line::from(vec![
                Span::styled(
                    format!(" {:<20}", r.name),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(value, value_style),
                Span::styled(
                    format!("  [{}]", r.module),
                    Style::default().fg(Color::DarkGray),
                ),
                enhanced_metadata_span(r),
            ]);
            lines.push(maybe_highlight(line, selected_item, i));
        }
    }

    let panel = Paragraph::new(lines).block(block);
    frame.render_widget(panel, area);
}

fn summarized_enhanced_reading(
    profile: Option<&dyn DiagnosticProfile>,
    reading: &EnhancedReading,
    has_fuel_rail_summary: bool,
    has_vgt_summary: bool,
    has_injector_summary: bool,
) -> bool {
    (has_fuel_rail_summary
        && (reading_is_pair_input(profile, reading, &["fuel", "rail"])
            || reading_is_legacy_fuel_rail_alias(reading)))
        || (has_vgt_summary && reading_is_pair_input(profile, reading, &["vgt", "vane"]))
        || (has_injector_summary
            && reading_is_table_row(profile, reading, &["injector", "balance"]))
}

fn append_fuel_rail_summary(
    lines: &mut Vec<Line>,
    readings: &[EnhancedReading],
    state: &AppState,
    profile: Option<&dyn DiagnosticProfile>,
) -> bool {
    let actual_enhanced =
        enhanced_reading_for_pair_label(readings, profile, &["fuel", "rail"], PairRole::Actual)
            .or_else(|| legacy_fuel_rail_reading(readings, PairRole::Actual));
    let desired =
        enhanced_reading_for_pair_label(readings, profile, &["fuel", "rail"], PairRole::Desired)
            .or_else(|| legacy_fuel_rail_reading(readings, PairRole::Desired));
    let actual = state
        .domain
        .vehicle
        .fuel_rail_gauge_pressure
        .map(|value| (value, "kPa"))
        .or_else(|| enhanced_pressure_value(actual_enhanced));

    if actual.is_none() && actual_enhanced.is_none() && desired.is_none() {
        return false;
    }

    let actual_error = actual.is_none() && actual_enhanced.is_some_and(|r| r.last_error.is_some());
    let desired_error = desired.is_some_and(|r| r.last_error.is_some());
    let desired_value = enhanced_pressure_value(desired);
    let delta_psi = actual
        .and_then(|(actual, actual_unit)| pressure_as_psi(actual, actual_unit))
        .zip(
            desired_value
                .and_then(|(desired, desired_unit)| pressure_as_psi(desired, desired_unit)),
        )
        .map(|(actual, desired)| actual - desired);

    let mut spans = vec![Span::styled(
        " Fuel Rail ",
        Style::default().fg(Color::DarkGray),
    )];
    spans.push(Span::styled(
        "actual ",
        Style::default().fg(Color::DarkGray),
    ));
    push_pressure_span(&mut spans, state, actual, actual_error, Color::Cyan);
    spans.push(Span::styled(
        " / desired ",
        Style::default().fg(Color::DarkGray),
    ));
    push_pressure_span(&mut spans, state, desired_value, desired_error, Color::Cyan);
    spans.push(Span::styled(
        " / delta ",
        Style::default().fg(Color::DarkGray),
    ));
    push_delta_pressure_span(&mut spans, state, delta_psi);

    lines.push(Line::from(spans));
    true
}

fn push_pressure_span(
    spans: &mut Vec<Span<'static>>,
    state: &AppState,
    value: Option<(f64, &str)>,
    has_error: bool,
    ok_color: Color,
) {
    if has_error {
        spans.push(Span::styled(
            "ERR",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    } else if let Some((value, source_unit)) = value {
        let (value, unit) = display_pressure_from_unit(state, value, source_unit);
        spans.push(Span::styled(
            format!("{:.0} {}", value, unit),
            Style::default().fg(ok_color),
        ));
    } else {
        let unit = state.domain.display_pressure_value(0.0).1;
        spans.push(Span::styled(
            format!("-- {}", unit),
            Style::default().fg(Color::DarkGray),
        ));
    }
}

fn push_delta_pressure_span(spans: &mut Vec<Span<'static>>, state: &AppState, psi: Option<f64>) {
    if let Some(psi) = psi {
        let abs = psi.abs();
        let color = if abs >= 725.0 {
            Color::Red
        } else if abs >= 290.0 {
            Color::Yellow
        } else {
            Color::Green
        };
        let (value, unit) = state.domain.display_psi_value(psi);
        spans.push(Span::styled(
            format!("{:+.0} {}", value, unit),
            Style::default().fg(color),
        ));
    } else {
        let unit = state.domain.display_pressure_value(0.0).1;
        spans.push(Span::styled(
            format!("-- {}", unit),
            Style::default().fg(Color::DarkGray),
        ));
    }
}

fn enhanced_pressure_value(reading: Option<&EnhancedReading>) -> Option<(f64, &str)> {
    reading.and_then(|reading| reading.value.map(|value| (value, reading.unit.as_str())))
}

fn display_pressure_from_unit<'a>(
    state: &AppState,
    value: f64,
    unit: &'a str,
) -> (f64, Cow<'a, str>) {
    match unit {
        "kPa" => {
            let (value, unit) = state.domain.display_pressure_value(value);
            (value, Cow::Borrowed(unit))
        }
        "kPa abs" => {
            if state.domain.uses_us_customary_units() {
                (value * 0.145_037_737_7, Cow::Borrowed("psi abs"))
            } else {
                (value, Cow::Borrowed("kPa abs"))
            }
        }
        "psi" => {
            let (value, unit) = state.domain.display_psi_value(value);
            (value, Cow::Borrowed(unit))
        }
        _ => (value, Cow::Borrowed(unit)),
    }
}

fn pressure_as_psi(value: f64, unit: &str) -> Option<f64> {
    match unit {
        "kPa" | "kPa abs" => Some(value * 0.145_037_737_7),
        "psi" => Some(value),
        _ => None,
    }
}

fn append_vgt_summary(
    lines: &mut Vec<Line>,
    readings: &[EnhancedReading],
    _state: &AppState,
    profile: Option<&dyn DiagnosticProfile>,
) -> bool {
    let actual =
        enhanced_reading_for_pair_label(readings, profile, &["vgt", "vane"], PairRole::Actual);
    let desired =
        enhanced_reading_for_pair_label(readings, profile, &["vgt", "vane"], PairRole::Desired);

    let mut appended = false;
    if let (Some(actual), Some(desired)) =
        (actual.and_then(|r| r.value), desired.and_then(|r| r.value))
    {
        let err = actual - desired;
        let error_style = if err.abs() >= 15.0 {
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
        } else if err.abs() > 5.0 {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Green)
        };
        lines.push(Line::from(vec![
            Span::styled(" VGT ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("actual {:.1}% / desired {:.1}% / error ", actual, desired),
                Style::default().fg(Color::Cyan),
            ),
            Span::styled(format!("{:+.1}%", err), error_style),
        ]));
        appended = true;
    }

    appended
}

fn append_injector_balance_summary(
    lines: &mut Vec<Line>,
    readings: &[EnhancedReading],
    width: u16,
    profile: Option<&dyn DiagnosticProfile>,
) -> bool {
    if !(1..=8).any(|cyl| injector_balance_reading(profile, readings, cyl).is_some()) {
        return false;
    }

    if width >= 74 {
        lines.push(Line::from(Span::styled(
            " Injector Balance (mm3)",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(injector_balance_header_line(1..=8, " Cyl  "));
        lines.push(injector_balance_value_line(
            profile,
            readings,
            1..=8,
            " mm3  ",
        ));
    } else {
        lines.push(Line::from(Span::styled(
            " Injector Balance (mm3)",
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(injector_balance_header_line(1..=4, " Cyl  "));
        lines.push(injector_balance_value_line(
            profile,
            readings,
            1..=4,
            " mm3  ",
        ));
        lines.push(injector_balance_header_line(5..=8, " Cyl  "));
        lines.push(injector_balance_value_line(
            profile,
            readings,
            5..=8,
            " mm3  ",
        ));
    }
    true
}

fn injector_balance_header_line(
    cylinders: std::ops::RangeInclusive<u8>,
    prefix: &'static str,
) -> Line<'static> {
    let mut spans = Vec::new();
    spans.push(Span::styled(prefix, Style::default().fg(Color::DarkGray)));
    for cyl in cylinders {
        spans.push(Span::styled("|", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("  C{cyl}  "),
            Style::default().fg(Color::White),
        ));
    }
    Line::from(spans)
}

fn injector_balance_value_line(
    profile: Option<&dyn DiagnosticProfile>,
    readings: &[EnhancedReading],
    cylinders: std::ops::RangeInclusive<u8>,
    prefix: &'static str,
) -> Line<'static> {
    let mut spans = Vec::new();
    spans.push(Span::styled(prefix, Style::default().fg(Color::DarkGray)));
    for cyl in cylinders {
        spans.push(Span::styled("|", Style::default().fg(Color::DarkGray)));
        match injector_balance_reading(profile, readings, cyl) {
            Some(reading) if reading.last_error.is_some() => {
                spans.push(Span::styled(
                    format!("{:^6}", "ERR"),
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                ));
            }
            Some(reading) => match reading.value {
                Some(value) => {
                    let style = injector_balance_style(value);
                    spans.push(Span::styled(format!("{value:+6.1}"), style));
                }
                None => {
                    spans.push(Span::styled(
                        format!("{:^6}", "--"),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
            },
            None => {
                spans.push(Span::styled(
                    format!("{:^6}", "--"),
                    Style::default().fg(Color::DarkGray),
                ));
            }
        }
    }
    Line::from(spans)
}

fn injector_balance_style(value: f64) -> Style {
    let abs = value.abs();
    if abs >= 6.0 {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    } else if abs > 4.0 {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Cyan)
    }
}

fn injector_balance_reading<'a>(
    profile: Option<&dyn DiagnosticProfile>,
    readings: &'a [EnhancedReading],
    cylinder: u8,
) -> Option<&'a EnhancedReading> {
    if !(1..=8).contains(&cylinder) {
        return None;
    }
    enhanced_reading_for_table_label(
        readings,
        profile,
        &["injector", "balance"],
        cylinder.saturating_sub(1),
    )
}

fn selected_profile(state: &AppState) -> Option<&'static dyn DiagnosticProfile> {
    let id = state.profile_state.as_ref()?.selected_profile_id?;
    builtin_profile(ProfileId::new(id))
}

pub(crate) fn enhanced_reading_for_map_pair_role<'a>(
    state: &AppState,
    readings: &'a [EnhancedReading],
    role: PairRole,
) -> Option<&'a EnhancedReading> {
    let profile = selected_profile(state)?;
    let group_key =
        profile
            .signal_display()
            .iter()
            .find_map(|display| match display.composition {
                SignalComposition::Pair {
                    group_key,
                    role: PairRole::Actual,
                } if matches!(display.source, SignalDisplaySource::StandardPid(0x0B)) => {
                    Some(group_key)
                }
                _ => None,
            })?;
    enhanced_reading_for_pair_role(readings, Some(profile), group_key, role)
}

pub(crate) fn enhanced_reading_for_scalar_label<'a>(
    state: &AppState,
    readings: &'a [EnhancedReading],
    label_terms: &[&str],
) -> Option<&'a EnhancedReading> {
    let profile = selected_profile(state)?;
    profile
        .signal_display()
        .iter()
        .find(|display| {
            matches!(display.composition, SignalComposition::Scalar)
                && label_matches_terms(display.label, label_terms)
        })
        .and_then(|display| {
            enhanced_reading_for_display_source(readings, Some(profile), &display.source)
        })
}

fn enhanced_reading_for_pair_label<'a>(
    readings: &'a [EnhancedReading],
    profile: Option<&dyn DiagnosticProfile>,
    label_terms: &[&str],
    role: PairRole,
) -> Option<&'a EnhancedReading> {
    let profile = profile?;
    let group_key =
        profile
            .signal_display()
            .iter()
            .find_map(|display| match display.composition {
                SignalComposition::Pair {
                    group_key,
                    role: candidate_role,
                } if candidate_role == role && label_matches_terms(display.label, label_terms) => {
                    Some(group_key)
                }
                _ => None,
            })?;
    enhanced_reading_for_pair_role(readings, Some(profile), group_key, role)
}

fn enhanced_reading_for_pair_role<'a>(
    readings: &'a [EnhancedReading],
    profile: Option<&dyn DiagnosticProfile>,
    group_key: &str,
    role: PairRole,
) -> Option<&'a EnhancedReading> {
    profile?
        .signal_display()
        .iter()
        .find(|display| display_has_pair_role(display, group_key, role))
        .and_then(|display| enhanced_reading_for_display_source(readings, profile, &display.source))
}

fn enhanced_reading_for_table_label<'a>(
    readings: &'a [EnhancedReading],
    profile: Option<&dyn DiagnosticProfile>,
    label_terms: &[&str],
    row_index: u8,
) -> Option<&'a EnhancedReading> {
    let profile = profile?;
    let table_key =
        profile
            .signal_display()
            .iter()
            .find_map(|display| match display.composition {
                SignalComposition::TableRow { table_key, .. }
                    if label_matches_terms(display.label, label_terms) =>
                {
                    Some(table_key)
                }
                _ => None,
            })?;
    profile
        .signal_display()
        .iter()
        .find(|display| match display.composition {
            SignalComposition::TableRow {
                table_key: candidate,
                row_index: candidate_row,
                ..
            } => candidate == table_key && candidate_row == row_index,
            _ => false,
        })
        .and_then(|display| {
            enhanced_reading_for_display_source(readings, Some(profile), &display.source)
        })
}

fn enhanced_reading_for_display_source<'a>(
    readings: &'a [EnhancedReading],
    profile: Option<&dyn DiagnosticProfile>,
    source: &SignalDisplaySource,
) -> Option<&'a EnhancedReading> {
    match *source {
        SignalDisplaySource::ProfileSignal(signal_key) => {
            enhanced_reading_for_profile_signal(readings, profile, signal_key)
        }
        SignalDisplaySource::StandardPid(_) => None,
        SignalDisplaySource::Derived { input_keys, .. } => input_keys
            .iter()
            .find_map(|input| enhanced_reading_for_profile_signal(readings, profile, input)),
    }
}

pub(crate) fn enhanced_reading_for_profile_signal<'a>(
    readings: &'a [EnhancedReading],
    profile: Option<&dyn DiagnosticProfile>,
    signal_key: &str,
) -> Option<&'a EnhancedReading> {
    readings
        .iter()
        .find(|reading| reading_matches_profile_signal(reading, profile, signal_key))
}

fn reading_is_pair_input(
    profile: Option<&dyn DiagnosticProfile>,
    reading: &EnhancedReading,
    label_terms: &[&str],
) -> bool {
    let Some(profile) = profile else {
        return false;
    };
    profile
        .signal_display()
        .iter()
        .filter(|display| {
            matches!(display.composition, SignalComposition::Pair { .. })
                && label_matches_terms(display.label, label_terms)
        })
        .any(|display| reading_matches_display_source(reading, Some(profile), &display.source))
}

fn reading_is_table_row(
    profile: Option<&dyn DiagnosticProfile>,
    reading: &EnhancedReading,
    label_terms: &[&str],
) -> bool {
    let Some(profile) = profile else {
        return false;
    };
    profile
        .signal_display()
        .iter()
        .filter(|display| {
            matches!(display.composition, SignalComposition::TableRow { .. })
                && label_matches_terms(display.label, label_terms)
        })
        .any(|display| reading_matches_display_source(reading, Some(profile), &display.source))
}

fn reading_matches_display_source(
    reading: &EnhancedReading,
    profile: Option<&dyn DiagnosticProfile>,
    source: &SignalDisplaySource,
) -> bool {
    match *source {
        SignalDisplaySource::ProfileSignal(signal_key) => {
            reading_matches_profile_signal(reading, profile, signal_key)
        }
        SignalDisplaySource::StandardPid(_) => false,
        SignalDisplaySource::Derived { input_keys, .. } => input_keys
            .iter()
            .any(|input| reading_matches_profile_signal(reading, profile, input)),
    }
}

fn reading_matches_profile_signal(
    reading: &EnhancedReading,
    profile: Option<&dyn DiagnosticProfile>,
    signal_key: &str,
) -> bool {
    reading
        .evidence
        .as_deref()
        .is_some_and(|evidence| evidence_capability_key(evidence) == Some(signal_key))
        || profile_signal_did(profile, signal_key).is_some_and(|did| reading.did == did)
}

fn evidence_capability_key(evidence: &str) -> Option<&str> {
    evidence.rsplit_once(':').map(|(_, capability)| capability)
}

fn profile_signal_did(profile: Option<&dyn DiagnosticProfile>, signal_key: &str) -> Option<u16> {
    let signal = profile?
        .signals()
        .iter()
        .find(|signal| signal.key == signal_key)?;
    let did = signal.request_data.get(..2)?;
    Some(u16::from_be_bytes([did[0], did[1]]))
}

fn label_matches_terms(label: &str, terms: &[&str]) -> bool {
    terms
        .iter()
        .all(|term| contains_ascii_ignore_case(label, term))
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn display_has_pair_role(
    display: &SignalDisplayDefinition,
    group_key: &str,
    role: PairRole,
) -> bool {
    matches!(
        display.composition,
        SignalComposition::Pair {
            group_key: candidate,
            role: candidate_role
        } if candidate == group_key && candidate_role == role
    )
}

fn legacy_fuel_rail_reading(
    readings: &[EnhancedReading],
    role: PairRole,
) -> Option<&EnhancedReading> {
    readings
        .iter()
        .find(|reading| legacy_fuel_rail_role(reading) == Some(role))
}

fn reading_is_legacy_fuel_rail_alias(reading: &EnhancedReading) -> bool {
    legacy_fuel_rail_role(reading).is_some()
}

fn legacy_fuel_rail_role(reading: &EnhancedReading) -> Option<PairRole> {
    if reading.name.eq_ignore_ascii_case("fuel rail actual") {
        Some(PairRole::Actual)
    } else if reading.name.eq_ignore_ascii_case("fuel rail desired") {
        Some(PairRole::Desired)
    } else {
        None
    }
}

fn enhanced_metadata_span(reading: &EnhancedReading) -> Span<'static> {
    if let Some(confidence) = reading.confidence.as_deref() {
        Span::styled(
            format!("  {confidence}"),
            Style::default().fg(Color::DarkGray),
        )
    } else {
        Span::raw("")
    }
}

fn enhanced_value_text(reading: &EnhancedReading, state: &AppState) -> (String, Style) {
    if reading.last_error.is_some() {
        return (
            "ERR".to_string(),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        );
    }

    match reading.value {
        Some(value) => {
            let (value, unit) = state.domain.display_unit_value(value, &reading.unit);
            (
                format!("{:.2} {}", value, unit),
                Style::default().fg(Color::Cyan),
            )
        }
        None if reading.unit.is_empty() => ("--".to_string(), Style::default().fg(Color::DarkGray)),
        None => (
            format!("-- {}", reading.unit),
            Style::default().fg(Color::DarkGray),
        ),
    }
}

// ─── O2 Sensors panel ────────────────────────────────────────────────────────

pub(crate) fn render_full_o2_sensors(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    block: Block,
    selected_item: Option<usize>,
) {
    let readings = &state.domain.o2_readings;

    let mut lines: Vec<Line> = Vec::new();

    if readings.is_empty() {
        lines.push(Line::from(Span::styled(
            " No O2 sensor data",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (i, r) in readings.iter().enumerate() {
            let line = Line::from(vec![
                Span::styled(
                    format!(" {:<6}", r.sensor),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:<22}", r.test_name),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    format!("{:.4} {}", r.value, r.unit),
                    Style::default().fg(Color::Green),
                ),
            ]);
            lines.push(maybe_highlight(line, selected_item, i));
        }
    }

    let panel = Paragraph::new(lines).block(block);
    frame.render_widget(panel, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_profile() -> &'static dyn DiagnosticProfile {
        builtin_profile(ProfileId::new("gm.gmt800.lly.class2")).expect("test profile")
    }

    fn reading_for_signal(signal_key: &str, name: &str) -> EnhancedReading {
        EnhancedReading {
            did: profile_signal_did(Some(test_profile()), signal_key).expect("profile signal DID"),
            module: "ECM".to_string(),
            name: name.to_string(),
            value: Some(42.0),
            unit: "psi".to_string(),
            last_error: None,
            confidence: None,
            evidence: None,
        }
    }

    fn reading_with_evidence(signal_key: &str, name: &str) -> EnhancedReading {
        EnhancedReading {
            did: 1,
            module: "ECM".to_string(),
            name: name.to_string(),
            value: Some(42.0),
            unit: "psi".to_string(),
            last_error: None,
            confidence: None,
            evidence: Some(format!("gm.gmt800.lly.class2:{signal_key}")),
        }
    }

    #[test]
    fn profile_signal_lookup_prefers_evidence_key() {
        let readings = [reading_with_evidence("lly.1543", "VGT vane actual")];

        let reading =
            enhanced_reading_for_profile_signal(&readings, Some(test_profile()), "lly.1543")
                .expect("evidence-keyed reading");

        assert_eq!(reading.name, "VGT vane actual");
    }

    #[test]
    fn profile_signal_lookup_falls_back_to_profile_signal_did() {
        let readings = [reading_for_signal("lly.1543", "VGT vane actual")];

        let reading =
            enhanced_reading_for_profile_signal(&readings, Some(test_profile()), "lly.1543")
                .expect("DID-keyed reading");

        assert_eq!(reading.name, "VGT vane actual");
    }

    #[test]
    fn summarized_reading_uses_pair_display_metadata() {
        let reading = reading_for_signal("lly.1543", "VGT vane actual");

        assert!(summarized_enhanced_reading(
            Some(test_profile()),
            &reading,
            false,
            true,
            false
        ));
        assert!(!summarized_enhanced_reading(
            Some(test_profile()),
            &reading,
            true,
            false,
            false
        ));
    }

    #[test]
    fn injector_lookup_uses_table_row_display_metadata() {
        let readings = [reading_for_signal("lly.1634", "injector balance cyl 6")];

        let reading =
            injector_balance_reading(Some(test_profile()), &readings, 6).expect("cylinder row");

        assert_eq!(reading.name, "injector balance cyl 6");
    }

    #[test]
    fn legacy_fuel_rail_alias_suppresses_without_did_literal() {
        let reading = EnhancedReading {
            did: 1,
            module: "ECM".to_string(),
            name: "fuel rail desired".to_string(),
            value: Some(42.0),
            unit: "psi".to_string(),
            last_error: None,
            confidence: None,
            evidence: None,
        };

        assert!(summarized_enhanced_reading(
            Some(test_profile()),
            &reading,
            true,
            false,
            false
        ));
        assert!(!summarized_enhanced_reading(
            Some(test_profile()),
            &reading,
            false,
            true,
            false
        ));
    }
}
