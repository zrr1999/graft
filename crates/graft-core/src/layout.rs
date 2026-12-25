//! General corridor-based layered swimlane DAG layout engine (zero hardcoded node IDs).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::graph::GraphSnapshot;
use crate::plan::TrackKind;

const MARGIN_X: f64 = 16.0;
const COL_W: f64 = 246.0;
const GUTTER_W: f64 = 56.0;
const NODE_H: f64 = 62.0;
const ROW_STEP: f64 = 84.0;
const COL_HEAD_H: f64 = 48.0;
const LANE_HEAD: f64 = 30.0;
const LANE_PAD_B: f64 = 18.0;
const BASE_LANE_GAP: f64 = 26.0;
const CORRIDOR_STEP: f64 = 8.0;
const BAND_CARD_W: f64 = 258.0;
const BAND_CARD_GAP: f64 = 18.0;
const BAND_DIVIDER_GAP: f64 = 30.0;
const RIGHT_GUTTER_PAD: f64 = 44.0;

/// Column header rectangle rendered at the top of the SVG.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColumnHeader {
    pub id: String,
    pub x: f64,
    pub w: f64,
    pub title: String,
    pub sub: String,
    pub preview: bool,
}

/// Swimlane or bottom band background frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneBand {
    pub id: String,
    pub label: String,
    pub kind: TrackKind,
    pub sub: String,
    pub top: f64,
    pub height: f64,
    pub bottom: f64,
    pub body_top: f64,
    pub rows: usize,
}

/// Placed node rectangle inside the SVG coordinate system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePos {
    pub id: String,
    pub track: String,
    pub col: usize,
    pub row: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Routed dependency or overlap edge path ready for SVG rendering.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoutedEdge {
    /// `"dep"` or `"overlap"`.
    pub kind: String,
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub conflict: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub d: String,
    pub lx: f64,
    pub ly: f64,
}

/// Precomputed geometry emitted into `graph.json` so the Svelte UI needs no layout heuristics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphLayout {
    pub width: f64,
    pub height: f64,
    pub pipe_bottom: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band_divider_y: Option<f64>,
    pub columns: Vec<ColumnHeader>,
    pub col_guides: Vec<f64>,
    pub lanes: Vec<LaneBand>,
    pub bands: Vec<LaneBand>,
    pub nodes: BTreeMap<String, NodePos>,
    pub edges: Vec<RoutedEdge>,
}

/// Internal candidate edge before path strings are generated.
#[derive(Clone, Debug)]
struct EdgeSpec {
    kind: &'static str,
    from: String,
    to: String,
    conflict: bool,
    label: String,
}

/// Compute a deterministic, node-box-safe swimlane DAG layout for `snapshot`.
pub fn compute_layout(snapshot: &GraphSnapshot) -> GraphLayout {
    let stage_index: BTreeMap<&str, usize> = snapshot
        .stages
        .iter()
        .enumerate()
        .map(|(idx, st)| (st.id.as_str(), idx))
        .collect();
    let num_cols = snapshot.stages.len().max(1);
    let col_x: Vec<f64> = (0..num_cols)
        .map(|i| MARGIN_X + (i as f64) * (COL_W + GUTTER_W))
        .collect();
    let svg_w = MARGIN_X * 2.0
        + (num_cols as f64) * COL_W
        + ((num_cols - 1) as f64) * GUTTER_W
        + RIGHT_GUTTER_PAD;

    let columns: Vec<ColumnHeader> = snapshot
        .stages
        .iter()
        .enumerate()
        .map(|(idx, st)| ColumnHeader {
            id: st.id.clone(),
            x: col_x[idx],
            w: COL_W,
            title: st.title.clone(),
            sub: st.sub.clone(),
            preview: st.preview,
        })
        .collect();
    let col_guides: Vec<f64> = (0..num_cols.saturating_sub(1))
        .map(|i| col_x[i] + COL_W + GUTTER_W / 2.0)
        .collect();

    let lane_tracks: Vec<_> = snapshot
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Lane)
        .collect();
    let band_tracks: Vec<_> = snapshot
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Band)
        .collect();

    // Assign (col, row) inside each lane track.
    let mut lane_cells: BTreeMap<&str, Vec<(String, usize, usize)>> = BTreeMap::new();
    let mut lane_rows: BTreeMap<&str, usize> = BTreeMap::new();
    for track in &lane_tracks {
        let mut occupied: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut next_free: BTreeMap<usize, usize> = BTreeMap::new();
        let mut placed = Vec::new();
        let mut max_row = 0usize;
        for node in snapshot.nodes.iter().filter(|n| n.track == track.id) {
            let col = node
                .stage
                .as_deref()
                .and_then(|s| stage_index.get(s).copied())
                .unwrap_or(0);
            let mut row = node
                .row
                .unwrap_or_else(|| *next_free.get(&col).unwrap_or(&0));
            while occupied.contains(&(col, row)) {
                row += 1;
            }
            occupied.insert((col, row));
            if node.row.is_none() {
                next_free.insert(col, row + 1);
            }
            max_row = max_row.max(row);
            placed.push((node.id.clone(), col, row));
        }
        lane_rows.insert(track.id.as_str(), max_row + 1);
        lane_cells.insert(track.id.as_str(), placed);
    }

    // Assign grid cells inside each band track.
    let max_band_cols = ((svg_w - MARGIN_X * 2.0 + BAND_CARD_GAP) / (BAND_CARD_W + BAND_CARD_GAP))
        .floor()
        .max(1.0) as usize;
    let mut band_cells: BTreeMap<&str, Vec<(String, usize, usize)>> = BTreeMap::new();
    let mut band_rows: BTreeMap<&str, usize> = BTreeMap::new();
    for track in &band_tracks {
        let mut placed = Vec::new();
        let mut max_row = 0usize;
        for (idx, node) in snapshot
            .nodes
            .iter()
            .filter(|n| n.track == track.id)
            .enumerate()
        {
            let col = idx % max_band_cols;
            let row = idx / max_band_cols;
            max_row = max_row.max(row);
            placed.push((node.id.clone(), col, row));
        }
        band_rows.insert(track.id.as_str(), max_row + 1);
        band_cells.insert(track.id.as_str(), placed);
    }

    // Collect candidate edges whose endpoints both exist in SVG lanes/bands.
    let lane_node_meta: BTreeMap<&str, (usize, usize, usize)> = lane_tracks
        .iter()
        .enumerate()
        .flat_map(|(t_idx, track)| {
            lane_cells
                .get(track.id.as_str())
                .into_iter()
                .flatten()
                .map(move |(id, col, row)| (id.as_str(), (t_idx, *col, *row)))
        })
        .collect();
    let svg_node_ids: BTreeSet<&str> = lane_node_meta
        .keys()
        .copied()
        .chain(
            band_cells
                .values()
                .flat_map(|v| v.iter().map(|(id, _, _)| id.as_str())),
        )
        .collect();

    let mut raw_edges = Vec::new();
    for node in &snapshot.nodes {
        if !svg_node_ids.contains(node.id.as_str()) {
            continue;
        }
        for dep in &node.deps {
            if svg_node_ids.contains(dep.as_str()) {
                raw_edges.push(EdgeSpec {
                    kind: "dep",
                    from: dep.clone(),
                    to: node.id.clone(),
                    conflict: false,
                    label: String::new(),
                });
            }
        }
    }
    for ov in &snapshot.overlaps {
        if ov.graph && svg_node_ids.contains(ov.a.as_str()) && svg_node_ids.contains(ov.b.as_str())
        {
            let label = if ov.conflict {
                format!("!{}", ov.count)
            } else {
                format!("{}f", ov.count)
            };
            raw_edges.push(EdgeSpec {
                kind: "overlap",
                from: ov.a.clone(),
                to: ov.b.clone(),
                conflict: ov.conflict,
                label,
            });
        }
    }

    // Pre-assign horizontal corridor indices so gaps grow cleanly to fit every skip/backward edge.
    let num_gaps = lane_tracks.len() + usize::from(!band_tracks.is_empty());
    let mut corridor_counts = vec![0usize; num_gaps.max(1)];
    let mut edge_corridor: Vec<Option<usize>> = Vec::with_capacity(raw_edges.len());
    for edge in &raw_edges {
        let m_from = lane_node_meta.get(edge.from.as_str());
        let m_to = lane_node_meta.get(edge.to.as_str());
        let corridor = match (m_from, m_to) {
            (Some(&(t1, c1, _)), Some(&(t2, c2, _))) if c2 > c1 + 1 || c2 < c1 => {
                // Prefer the gap immediately below the upper endpoint's lane, or bottom gap if last lane.
                let base_lane = t1.min(t2);
                let gap_idx = base_lane.min(corridor_counts.len() - 1);
                corridor_counts[gap_idx] += 1;
                Some(gap_idx)
            }
            (Some(&(t1, _, _)), None) | (None, Some(&(t1, _, _))) => {
                let gap_idx = lane_tracks
                    .len()
                    .saturating_sub(1)
                    .max(t1)
                    .min(corridor_counts.len() - 1);
                corridor_counts[gap_idx] += 1;
                Some(gap_idx)
            }
            _ => None,
        };
        edge_corridor.push(corridor);
    }

    // Compute vertical coordinates for lanes and bands with dynamic corridor height.
    let mut lanes = Vec::with_capacity(lane_tracks.len());
    let mut y = COL_HEAD_H + 10.0;
    let mut gap_y: Vec<f64> = Vec::with_capacity(corridor_counts.len());
    let mut gap_slots: Vec<usize> = vec![0; corridor_counts.len()];
    let mut node_pos: BTreeMap<String, NodePos> = BTreeMap::new();

    for (idx, track) in lane_tracks.iter().enumerate() {
        let rows = *lane_rows.get(track.id.as_str()).unwrap_or(&1);
        let h = LANE_HEAD + ((rows - 1) as f64) * ROW_STEP + NODE_H + LANE_PAD_B;
        let body_top = y + LANE_HEAD;
        lanes.push(LaneBand {
            id: track.id.clone(),
            label: track.label.clone(),
            kind: track.kind,
            sub: track.sub.clone(),
            top: y,
            height: h,
            bottom: y + h,
            body_top,
            rows,
        });
        if let Some(cells) = lane_cells.get(track.id.as_str()) {
            for (id, col, row) in cells {
                node_pos.insert(
                    id.clone(),
                    NodePos {
                        id: id.clone(),
                        track: track.id.clone(),
                        col: *col,
                        row: *row,
                        x: col_x[*col],
                        y: body_top + (*row as f64) * ROW_STEP,
                        w: COL_W,
                        h: NODE_H,
                    },
                );
            }
        }
        let needed_gap = if idx + 1 < lane_tracks.len() {
            BASE_LANE_GAP + (corridor_counts.get(idx).copied().unwrap_or(0) as f64) * CORRIDOR_STEP
        } else {
            let last_count = corridor_counts.get(idx).copied().unwrap_or(0);
            if band_tracks.is_empty() {
                18.0 + (last_count as f64) * CORRIDOR_STEP
            } else {
                BAND_DIVIDER_GAP + (last_count as f64) * CORRIDOR_STEP
            }
        };
        gap_y.push(y + h + needed_gap / 2.0);
        y += h + needed_gap;
    }

    let pipe_bottom = lanes.last().map_or(COL_HEAD_H + 10.0, |l| l.bottom);
    let band_divider_y = if !band_tracks.is_empty() {
        gap_y
            .last()
            .copied()
            .or(Some(pipe_bottom + BAND_DIVIDER_GAP / 2.0))
    } else {
        None
    };

    let mut bands = Vec::with_capacity(band_tracks.len());
    for (idx, track) in band_tracks.iter().enumerate() {
        let rows = *band_rows.get(track.id.as_str()).unwrap_or(&1);
        let h = LANE_HEAD + ((rows - 1) as f64) * ROW_STEP + NODE_H + LANE_PAD_B;
        let body_top = y + LANE_HEAD;
        bands.push(LaneBand {
            id: track.id.clone(),
            label: track.label.clone(),
            kind: track.kind,
            sub: track.sub.clone(),
            top: y,
            height: h,
            bottom: y + h,
            body_top,
            rows,
        });
        if let Some(cells) = band_cells.get(track.id.as_str()) {
            for (id, col, row) in cells {
                node_pos.insert(
                    id.clone(),
                    NodePos {
                        id: id.clone(),
                        track: track.id.clone(),
                        col: *col,
                        row: *row,
                        x: MARGIN_X + (*col as f64) * (BAND_CARD_W + BAND_CARD_GAP),
                        y: body_top + (*row as f64) * ROW_STEP,
                        w: BAND_CARD_W,
                        h: NODE_H,
                    },
                );
            }
        }
        y += h + if idx + 1 < band_tracks.len() {
            18.0
        } else {
            12.0
        };
    }

    // Track per-column vertical gutter slots and per-node incoming port stagger.
    let mut gutter_slots = vec![0usize; num_cols + 1];
    let mut target_in_count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut target_in_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for edge in &raw_edges {
        if let (Some(a), Some(b)) = (
            node_pos.get(edge.from.as_str()),
            node_pos.get(edge.to.as_str()),
        ) && !a.track.is_empty()
            && b.col == a.col + 1
            && lane_node_meta.contains_key(edge.from.as_str())
            && lane_node_meta.contains_key(edge.to.as_str())
        {
            *target_in_count.entry(edge.to.as_str()).or_insert(0) += 1;
        }
    }

    let mut edges = Vec::with_capacity(raw_edges.len());
    for (idx, edge) in raw_edges.iter().enumerate() {
        let (Some(pa), Some(pb)) = (node_pos.get(&edge.from), node_pos.get(&edge.to)) else {
            continue;
        };
        let in_lane_a = lane_node_meta.contains_key(edge.from.as_str());
        let in_lane_b = lane_node_meta.contains_key(edge.to.as_str());

        let (d, lx, ly) = if in_lane_a && in_lane_b && pa.col == pb.col {
            let (top, bot) = if pa.y <= pb.y { (pa, pb) } else { (pb, pa) };
            let same_track = pa.track == pb.track;
            let row_diff = pa.row.abs_diff(pb.row);
            if same_track && row_diff == 1 {
                // Case 1: straight vertical line between adjacent rows in the same lane/column.
                let x = if edge.kind == "dep" {
                    top.x + top.w * 0.5
                } else {
                    top.x + top.w - 26.0
                };
                let y1 = top.y + top.h;
                let y2 = bot.y;
                (
                    format!("M{x:.1},{y1:.1} L{x:.1},{y2:.1}"),
                    x,
                    (y1 + y2) * 0.5,
                )
            } else {
                // Case 2: same column across tracks or non-adjacent rows via right-side gutter.
                let slot = take_slot(&mut gutter_slots, pa.col);
                let gx = gutter_x(pa.x + pa.w, slot, GUTTER_W);
                let sy = if pa.y < pb.y {
                    pa.y + pa.h - 14.0
                } else {
                    pa.y + 14.0
                };
                let ey = if pa.y < pb.y {
                    pb.y + 14.0
                } else {
                    pb.y + pb.h - 14.0
                };
                let path = rounded_right_u(pa.x + pa.w, sy, gx, ey);
                (path, gx, (sy + ey) * 0.5)
            }
        } else if in_lane_a && in_lane_b && pb.col == pa.col + 1 {
            // Case 3: adjacent forward column — smooth cubic Bezier strictly within the open gutter.
            let x1 = pa.x + pa.w;
            let y1 = pa.y + pa.h * 0.5;
            let x2 = pb.x;
            let total_in = target_in_count.get(edge.to.as_str()).copied().unwrap_or(1);
            let cur_in = {
                let entry = target_in_idx.entry(edge.to.as_str()).or_insert(0);
                let v = *entry;
                *entry += 1;
                v
            };
            let stagger = if total_in <= 1 {
                0.0
            } else {
                let span = ((total_in - 1) as f64 * 10.0).min(NODE_H - 24.0);
                -span * 0.5 + (cur_in as f64) * (span / ((total_in - 1) as f64))
            };
            let y2 = pb.y + pb.h * 0.5 + stagger;
            let dx = (x2 - x1) * 0.48;
            let t = if edge.kind == "overlap" { 0.42 } else { 0.5 };
            let (lx, ly) = cubic_point(x1, y1, x1 + dx, y1, x2 - dx, y2, x2, y2, t);
            (
                format!(
                    "M{x1:.1},{y1:.1} C{:.1},{y1:.1} {:.1},{y2:.1} {x2:.1},{y2:.1}",
                    x1 + dx,
                    x2 - dx
                ),
                lx,
                ly,
            )
        } else if let Some(gap_idx) = edge_corridor[idx] {
            // Case 4: multi-column skip, backward edge, or band<->lane edge via horizontal corridor.
            let slot_h = gap_slots[gap_idx];
            gap_slots[gap_idx] += 1;
            let count = corridor_counts[gap_idx].max(1);
            let via_y = gap_y[gap_idx] - ((count - 1) as f64 * CORRIDOR_STEP) * 0.5
                + (slot_h as f64) * CORRIDOR_STEP;

            let src_right = pa.x + pa.w;
            let slot_a = take_slot(&mut gutter_slots, pa.col.min(num_cols));
            let gx1 = if in_lane_a {
                gutter_x(src_right, slot_a, GUTTER_W)
            } else {
                svg_w - 16.0 - ((slot_a % 3) as f64) * 8.0
            };
            let slot_b = take_slot(&mut gutter_slots, pb.col.saturating_sub(1).min(num_cols));
            let gx2 = if in_lane_b && pb.col > 0 {
                pb.x - 14.0 - ((slot_b % 3) as f64) * 9.0
            } else if in_lane_b {
                (pb.x - 12.0).max(4.0)
            } else {
                svg_w - 24.0 - ((slot_b % 3) as f64) * 8.0
            };

            let sy = if via_y >= pa.y + pa.h * 0.5 {
                pa.y + pa.h - 14.0
            } else {
                pa.y + 14.0
            };
            let ey = if via_y >= pb.y + pb.h * 0.5 {
                pb.y + pb.h - 14.0
            } else {
                pb.y + 14.0
            };
            let target_x = if in_lane_b { pb.x } else { pb.x + pb.w };
            let path = rounded_corridor_path(src_right, sy, gx1, via_y, gx2, ey, target_x);
            (path, (gx1 + gx2) * 0.5, via_y)
        } else {
            // Same band horizontal/vertical direct link.
            let x1 = pa.x + pa.w;
            let y1 = pa.y + pa.h * 0.5;
            let x2 = pb.x;
            let y2 = pb.y + pb.h * 0.5;
            if (y1 - y2).abs() < 1.0 && x2 > x1 {
                (
                    format!("M{x1:.1},{y1:.1} L{x2:.1},{y2:.1}"),
                    (x1 + x2) * 0.5,
                    y1,
                )
            } else {
                let top = if pa.y <= pb.y { pa } else { pb };
                let bot = if pa.y <= pb.y { pb } else { pa };
                let mid_y = (top.y + top.h + bot.y) * 0.5;
                let path = format!(
                    "M{:.1},{:.1} L{:.1},{mid_y:.1} L{:.1},{mid_y:.1} L{:.1},{:.1}",
                    pa.x + pa.w * 0.5,
                    if pa.y <= pb.y { pa.y + pa.h } else { pa.y },
                    pa.x + pa.w * 0.5,
                    pb.x + pb.w * 0.5,
                    pb.x + pb.w * 0.5,
                    if pa.y <= pb.y { pb.y } else { pb.y + pb.h },
                );
                (path, (pa.x + pb.x + pa.w) * 0.5, mid_y)
            }
        };

        edges.push(RoutedEdge {
            kind: edge.kind.to_string(),
            from: edge.from.clone(),
            to: edge.to.clone(),
            conflict: edge.conflict,
            label: edge.label.clone(),
            d,
            lx,
            ly,
        });
    }

    let svg_h = y.max(COL_HEAD_H + 80.0);
    GraphLayout {
        width: svg_w,
        height: svg_h,
        pipe_bottom,
        band_divider_y,
        columns,
        col_guides,
        lanes,
        bands,
        nodes: node_pos,
        edges,
    }
}

fn take_slot(slots: &mut [usize], idx: usize) -> usize {
    let slot = slots[idx];
    slots[idx] += 1;
    slot
}

fn gutter_x(col_right: f64, slot: usize, gutter_w: f64) -> f64 {
    let usable = (gutter_w - 20.0).max(12.0);
    let offset = 10.0 + ((slot % 4) as f64) * (usable / 3.0);
    col_right + offset
}

fn rounded_right_u(sx: f64, sy: f64, gx: f64, ey: f64) -> String {
    let dy = ey - sy;
    let r = (dy.abs() * 0.5).min(9.0).min((gx - sx).max(1.0) * 0.5);
    let dr = if dy >= 0.0 { r } else { -r };
    format!(
        "M{sx:.1},{sy:.1} L{:.1},{sy:.1} Q{gx:.1},{sy:.1} {gx:.1},{:.1} L{gx:.1},{:.1} Q{gx:.1},{ey:.1} {:.1},{ey:.1} L{sx:.1},{ey:.1}",
        gx - r,
        sy + dr,
        ey - dr,
        gx - r,
    )
}

fn rounded_corridor_path(
    sx: f64,
    sy: f64,
    gx1: f64,
    via_y: f64,
    gx2: f64,
    ey: f64,
    tx: f64,
) -> String {
    let d1 = if via_y >= sy { 1.0 } else { -1.0 };
    let r1 = (via_y - sy).abs().min(8.0).min((gx1 - sx).abs().max(1.0));
    let dir_x = if gx2 >= gx1 { 1.0 } else { -1.0 };
    let r_mid = ((gx2 - gx1).abs() * 0.5).min(8.0);
    let d2 = if ey >= via_y { 1.0 } else { -1.0 };
    let r2 = (ey - via_y).abs().min(8.0).min((tx - gx2).abs().max(1.0));
    format!(
        "M{sx:.1},{sy:.1} L{:.1},{sy:.1} Q{gx1:.1},{sy:.1} {gx1:.1},{:.1} L{gx1:.1},{:.1} Q{gx1:.1},{via_y:.1} {:.1},{via_y:.1} L{:.1},{via_y:.1} Q{gx2:.1},{via_y:.1} {gx2:.1},{:.1} L{gx2:.1},{:.1} Q{gx2:.1},{ey:.1} {:.1},{ey:.1} L{tx:.1},{ey:.1}",
        gx1 - r1,
        sy + d1 * r1,
        via_y - d1 * r1,
        gx1 + dir_x * r_mid,
        gx2 - dir_x * r_mid,
        via_y + d2 * r2,
        ey - d2 * r2,
        gx2 + if tx >= gx2 { r2 } else { -r2 },
    )
}

#[allow(clippy::too_many_arguments)]
fn cubic_point(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    x3: f64,
    y3: f64,
    t: f64,
) -> (f64, f64) {
    let mt = 1.0 - t;
    let x =
        mt.powi(3) * x0 + 3.0 * mt.powi(2) * t * x1 + 3.0 * mt * t.powi(2) * x2 + t.powi(3) * x3;
    let y =
        mt.powi(3) * y0 + 3.0 * mt.powi(2) * t * y1 + 3.0 * mt * t.powi(2) * y2 + t.powi(3) * y3;
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{DiffStat, FileOverlap, GraphCounts, GraphNode, ProviderStatus};
    use crate::plan::{NodeStatus, StageSpec, TrackSpec};

    fn mk_node(id: &str, track: &str, stage: Option<&str>, deps: &[&str]) -> GraphNode {
        GraphNode {
            id: id.into(),
            title: id.into(),
            track: track.into(),
            stage: stage.map(String::from),
            row: None,
            status: NodeStatus::Cr,
            phase: None,
            branch: None,
            worktree: None,
            cr: None,
            url: None,
            sha: None,
            ps: None,
            ci: None,
            mergeable_to_base: Some(true),
            provider_mergeable: None,
            updated_at: None,
            ahead: 1,
            dirty_files: 0,
            merged_into_base: false,
            diff: DiffStat::default(),
            changed_files: vec![],
            deps: deps.iter().map(|s| (*s).to_string()).collect(),
            summary: String::new(),
            order_note: String::new(),
        }
    }

    fn seg_hits_rect(x1: f64, y1: f64, x2: f64, y2: f64, n: &NodePos) -> bool {
        let eps = 0.5;
        let rx1 = n.x + eps;
        let ry1 = n.y + eps;
        let rx2 = n.x + n.w - eps;
        let ry2 = n.y + n.h - eps;
        if (x1 - x2).abs() < 0.01 {
            let lo = y1.min(y2);
            let hi = y1.max(y2);
            x1 > rx1 && x1 < rx2 && hi > ry1 && lo < ry2
        } else if (y1 - y2).abs() < 0.01 {
            let lo = x1.min(x2);
            let hi = x1.max(x2);
            y1 > ry1 && y1 < ry2 && hi > rx1 && lo < rx2
        } else {
            false
        }
    }

    #[test]
    fn routes_complex_multi_lane_graph_without_nan_or_corridor_collisions() {
        let snap = GraphSnapshot {
            schema: 1,
            generated_at: "2026-12-24T00:00:00Z".into(),
            repo_root: "/repo".into(),
            base_ref: "origin/main".into(),
            base_sha: "abc".into(),
            title: "Complex".into(),
            stages: vec![
                StageSpec {
                    id: "s1".into(),
                    title: "S1".into(),
                    sub: String::new(),
                    preview: false,
                },
                StageSpec {
                    id: "s2".into(),
                    title: "S2".into(),
                    sub: String::new(),
                    preview: false,
                },
                StageSpec {
                    id: "s3".into(),
                    title: "S3".into(),
                    sub: String::new(),
                    preview: false,
                },
                StageSpec {
                    id: "preview".into(),
                    title: "Preview".into(),
                    sub: String::new(),
                    preview: true,
                },
            ],
            tracks: vec![
                TrackSpec {
                    id: "core".into(),
                    label: "Core".into(),
                    short: None,
                    kind: TrackKind::Lane,
                    sub: String::new(),
                },
                TrackSpec {
                    id: "api".into(),
                    label: "API".into(),
                    short: None,
                    kind: TrackKind::Lane,
                    sub: String::new(),
                },
                TrackSpec {
                    id: "worker".into(),
                    label: "Worker".into(),
                    short: None,
                    kind: TrackKind::Lane,
                    sub: String::new(),
                },
                TrackSpec {
                    id: "ops".into(),
                    label: "Ops".into(),
                    short: None,
                    kind: TrackKind::Band,
                    sub: String::new(),
                },
            ],
            nodes: vec![
                mk_node("c1", "core", Some("s1"), &[]),
                mk_node("c2", "core", Some("s2"), &["c1"]),
                mk_node("a1", "api", Some("s1"), &[]),
                mk_node("a2", "api", Some("s2"), &["a1", "c1"]),
                mk_node("a3", "api", Some("s3"), &["a1", "c1"]),
                mk_node("w1", "worker", Some("s2"), &["c1"]),
                mk_node("w2", "worker", Some("s3"), &["w1", "c2", "a2", "c1"]),
                mk_node("ops1", "ops", None, &[]),
                mk_node("ops2", "ops", None, &["ops1"]),
            ],
            overlaps: vec![FileOverlap {
                a: "a3".into(),
                b: "w2".into(),
                count: 4,
                files: vec!["a.rs".into(), "b.rs".into(), "c.rs".into(), "d.rs".into()],
                conflict: true,
                conflict_files: vec!["a.rs".into()],
                graph: true,
            }],
            counts: GraphCounts::default(),
            provider_status: ProviderStatus::default(),
            layout: None,
            next: None,
        };

        let lay = compute_layout(&snap);
        assert!(lay.width.is_finite() && lay.height.is_finite());
        assert_eq!(lay.nodes.len(), 9);
        assert!(!lay.edges.is_empty());

        for edge in &lay.edges {
            assert!(!edge.d.contains("NaN"), "NaN in path: {}", edge.d);
            assert!(edge.lx.is_finite() && edge.ly.is_finite());
            // Check horizontal/vertical straight segments from M/L commands against unrelated boxes.
            let mut cur = (0.0, 0.0);
            for tok in edge.d.split_whitespace() {
                if let Some(rest) = tok.strip_prefix('M') {
                    let (x, y) = rest.split_once(',').unwrap();
                    cur = (x.parse().unwrap(), y.parse().unwrap());
                } else if let Some(rest) = tok.strip_prefix('L') {
                    let (x, y) = rest.split_once(',').unwrap();
                    let next = (x.parse().unwrap(), y.parse().unwrap());
                    for (id, rect) in &lay.nodes {
                        if id == &edge.from || id == &edge.to {
                            continue;
                        }
                        assert!(
                            !seg_hits_rect(cur.0, cur.1, next.0, next.1, rect),
                            "edge {} -> {} segment {:?}->{:?} hits unrelated node {} ({:?})",
                            edge.from,
                            edge.to,
                            cur,
                            next,
                            id,
                            rect
                        );
                    }
                    cur = next;
                }
            }
        }
    }
}
