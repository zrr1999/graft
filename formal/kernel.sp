# Graft 0.0.1 Formal Decision Kernel (Spore).
#
# Models the pure decision rules mirrored by:
#   - crates/graft-core/src/next_actions.rs (node classification, priority rank, tie-break order)
#   - crates/graft-core/src/plan.rs (hidden sync_ref namespace rules, track/stage validity)

pub type NodeStatus {
    cases {
        case Merged;
        case Cr;
        case Local;
        case Preview;
        case Plan;
    }
}

pub type MergeBase {
    cases {
        case Clean;
        case Conflict;
        case Unknown;
    }
}

pub type Decision {
    cases {
        case Ignore;
        case NeedsRebase;
        case BlockedByDeps;
        case ReadyZeroConflict;
        case ReadyWithPeerConflict;
        case UnlockedPlan;
    }
}

pub type Cmp {
    cases {
        case Lt;
        case Eq;
        case Gt;
    }
}

pub type Side {
    cases {
        case A;
        case B;
    }
}

pub type RefNamespace {
    cases {
        case CustomHidden;
        case Heads;
        case Tags;
        case NonRef;
    }
}

pub type TrackKind {
    cases {
        case Lane;
        case Band;
        case Strip;
    }
}

fn not(b: Bool) -> Bool {
    if b { false } else { true }
}

fn eq_decision(a: Decision, b: Decision) -> Bool {
    match a {
        Decision.Ignore {} => match b { Decision.Ignore {} => true, _ => false },
        Decision.NeedsRebase {} => match b { Decision.NeedsRebase {} => true, _ => false },
        Decision.BlockedByDeps {} => match b { Decision.BlockedByDeps {} => true, _ => false },
        Decision.ReadyZeroConflict {} => match b { Decision.ReadyZeroConflict {} => true, _ => false },
        Decision.ReadyWithPeerConflict {} => match b { Decision.ReadyWithPeerConflict {} => true, _ => false },
        Decision.UnlockedPlan {} => match b { Decision.UnlockedPlan {} => true, _ => false },
    }
}

fn eq_side(a: Side, b: Side) -> Bool {
    match a {
        Side.A {} => match b { Side.A {} => true, Side.B {} => false },
        Side.B {} => match b { Side.B {} => true, Side.A {} => false },
    }
}

pub fn is_active_git_candidate(status: NodeStatus) -> Bool {
    match status {
        NodeStatus.Cr {} => true,
        NodeStatus.Local {} => true,
        _ => false,
    }
}

pub fn is_merged_status(status: NodeStatus) -> Bool {
    match status {
        NodeStatus.Merged {} => true,
        _ => false,
    }
}

pub fn is_base_conflict(m: MergeBase) -> Bool {
    match m {
        MergeBase.Conflict {} => true,
        _ => false,
    }
}

pub fn decision_is_ready(d: Decision) -> Bool {
    match d {
        Decision.ReadyZeroConflict {} => true,
        _ => false,
    }
}

# Factored over plain Bool flags so proofs can induct directly without rewriting match terms.
pub fn classify_active_flags(
    merged_into_base: Bool,
    base_conflict: Bool,
    has_open_deps: Bool,
    has_peer_conflict: Bool
) -> Decision {
    if merged_into_base {
        Decision.Ignore {}
    } else if base_conflict {
        Decision.NeedsRebase {}
    } else if has_open_deps {
        Decision.BlockedByDeps {}
    } else if has_peer_conflict {
        Decision.ReadyWithPeerConflict {}
    } else {
        Decision.ReadyZeroConflict {}
    }
}

pub fn classify_node(
    status: NodeStatus,
    merged_into_base: Bool,
    mergeable_to_base: MergeBase,
    has_open_deps: Bool,
    has_peer_conflict: Bool
) -> Decision {
    match status {
        NodeStatus.Merged {} => Decision.Ignore {},
        NodeStatus.Preview {} => Decision.Ignore {},
        NodeStatus.Plan {} => if has_open_deps { Decision.BlockedByDeps {} } else { Decision.UnlockedPlan {} },
        NodeStatus.Cr {} => classify_active_flags(
            merged_into_base,
            is_base_conflict(mergeable_to_base),
            has_open_deps,
            has_peer_conflict
        ),
        NodeStatus.Local {} => classify_active_flags(
            merged_into_base,
            is_base_conflict(mergeable_to_base),
            has_open_deps,
            has_peer_conflict
        ),
    }
}

# Mirrors actions.sort_by_key in crates/graft-core/src/next_actions.rs:
#   0 = rebase (Recommended), 1 = merge_ready/open_cr (Recommended),
#   2 = start_plan (Optional), 3 = wait_deps/serialize_conflict (Waiting), 4 = ignore.
pub fn priority_rank(d: Decision) -> Int {
    match d {
        Decision.NeedsRebase {} => 0,
        Decision.ReadyZeroConflict {} => 1,
        Decision.UnlockedPlan {} => 2,
        Decision.BlockedByDeps {} => 3,
        Decision.ReadyWithPeerConflict {} => 3,
        Decision.Ignore {} => 4,
    }
}

pub fn cmp_int(a: Int, b: Int) -> Cmp {
    if a < b {
        Cmp.Lt {}
    } else if a > b {
        Cmp.Gt {}
    } else {
        Cmp.Eq {}
    }
}

pub fn pick_serial_from_cmp(
    down_cmp: Cmp,
    cr_a: Bool,
    cr_b: Bool,
    churn_cmp: Cmp,
    lex_a_le_b: Bool
) -> Side {
    match down_cmp {
        Cmp.Gt {} => Side.A {},
        Cmp.Lt {} => Side.B {},
        Cmp.Eq {} => {
            if cr_a, not(cr_b) {
                Side.A {}
            } else if not(cr_a), cr_b {
                Side.B {}
            } else {
                match churn_cmp {
                    Cmp.Lt {} => Side.A {},
                    Cmp.Gt {} => Side.B {},
                    Cmp.Eq {} => if lex_a_le_b { Side.A {} } else { Side.B {} },
                }
            }
        },
    }
}

pub fn pick_serial_first(
    down_a: Int,
    down_b: Int,
    cr_a: Bool,
    cr_b: Bool,
    churn_a: Int,
    churn_b: Int,
    lex_a_le_b: Bool
) -> Side {
    pick_serial_from_cmp(cmp_int(down_a, down_b), cr_a, cr_b, cmp_int(churn_a, churn_b), lex_a_le_b)
}

pub fn sync_ref_allowed(ns: RefNamespace) -> Bool {
    match ns {
        RefNamespace.CustomHidden {} => true,
        RefNamespace.Heads {} => false,
        RefNamespace.Tags {} => false,
        RefNamespace.NonRef {} => false,
    }
}

pub fn node_stage_valid(kind: TrackKind, has_stage: Bool, stage_exists: Bool) -> Bool {
    if has_stage {
        stage_exists
    } else {
        match kind {
            TrackKind.Lane {} => false,
            TrackKind.Band {} => true,
            TrackKind.Strip {} => true,
        }
    }
}

# Zero-overhead witness proving a node is classified as ReadyZeroConflict.
pub type VerifiedReadyMerge {
    pub field status: NodeStatus;
    pub field merged_into_base: Bool;
    pub field mergeable_to_base: MergeBase;
    pub field has_open_deps: Bool;
    pub field has_peer_conflict: Bool;
    pub erased field ready: when (
        decision_is_ready(
            classify_node(status, merged_into_base, mergeable_to_base, has_open_deps, has_peer_conflict)
        )
    );
}

# ── Compiler-Checked Formal Proofs ──────────────────────────────────────────

pub fn proof_merged_always_ignored(
    merged_into_base: Bool,
    mergeable_to_base: MergeBase,
    has_open_deps: Bool,
    has_peer_conflict: Bool
) -> (
    classify_node(NodeStatus.Merged {}, merged_into_base, mergeable_to_base, has_open_deps, has_peer_conflict)
    ~=Decision.Ignore {}
) {
    refl(Decision.Ignore {})
}

pub fn proof_preview_always_ignored(
    merged_into_base: Bool,
    mergeable_to_base: MergeBase,
    has_open_deps: Bool,
    has_peer_conflict: Bool
) -> (
    classify_node(NodeStatus.Preview {}, merged_into_base, mergeable_to_base, has_open_deps, has_peer_conflict)
    ~=Decision.Ignore {}
) {
    refl(Decision.Ignore {})
}

pub fn proof_merged_into_base_active_ignored(
    base_conflict: Bool,
    has_open_deps: Bool,
    has_peer_conflict: Bool
) -> (
    classify_active_flags(true, base_conflict, has_open_deps, has_peer_conflict) ~= Decision.Ignore {}
) {
    refl(Decision.Ignore {})
}

pub fn proof_base_conflict_forces_rebase(
    has_open_deps: Bool,
    has_peer_conflict: Bool
) -> (
    classify_active_flags(false, true, has_open_deps, has_peer_conflict) ~= Decision.NeedsRebase {}
) {
    refl(Decision.NeedsRebase {})
}

pub fn proof_open_deps_block_clean_active(has_peer_conflict: Bool) -> (
    classify_active_flags(false, false, true, has_peer_conflict) ~= Decision.BlockedByDeps {}
) {
    refl(Decision.BlockedByDeps {})
}

pub fn proof_peer_conflict_never_ready(
    merged_into_base: Bool,
    base_conflict: Bool,
    has_open_deps: Bool
) -> (
    decision_is_ready(classify_active_flags(merged_into_base, base_conflict, has_open_deps, true))
    ~=false
) {
    Bool.induct(
        m => decision_is_ready(classify_active_flags(m, base_conflict, has_open_deps, true)) ~= false,
        Bool.induct(
            c => decision_is_ready(classify_active_flags(false, c, has_open_deps, true)) ~= false,
            Bool.induct(
                d => decision_is_ready(classify_active_flags(false, false, d, true)) ~= false,
                refl(false),
                refl(false),
                has_open_deps
            ),
            refl(false),
            base_conflict
        ),
        refl(false),
        merged_into_base
    )
}

pub fn proof_plan_blocked_vs_unlocked(
    merged_into_base: Bool,
    mergeable_to_base: MergeBase,
    has_peer_conflict: Bool
) -> (
    if eq_decision(
        classify_node(NodeStatus.Plan {}, merged_into_base, mergeable_to_base, true, has_peer_conflict),
        Decision.BlockedByDeps {}
    ),
    eq_decision(
        classify_node(NodeStatus.Plan {}, merged_into_base, mergeable_to_base, false, has_peer_conflict),
        Decision.UnlockedPlan {}
    ) { true } else { false } ~= true
) {
    refl(true)
}

pub fn proof_downstream_gt_wins(
    cr_a: Bool,
    cr_b: Bool,
    churn_cmp: Cmp,
    lex_a_le_b: Bool
) -> (pick_serial_from_cmp(Cmp.Gt {}, cr_a, cr_b, churn_cmp, lex_a_le_b) ~= Side.A {}) {
    refl(Side.A {})
}

pub fn proof_downstream_lt_wins(
    cr_a: Bool,
    cr_b: Bool,
    churn_cmp: Cmp,
    lex_a_le_b: Bool
) -> (pick_serial_from_cmp(Cmp.Lt {}, cr_a, cr_b, churn_cmp, lex_a_le_b) ~= Side.B {}) {
    refl(Side.B {})
}

pub fn proof_cr_beats_local_on_equal_downstream(
    churn_cmp: Cmp,
    lex_a_le_b: Bool
) -> (pick_serial_from_cmp(Cmp.Eq {}, true, false, churn_cmp, lex_a_le_b) ~= Side.A {}) {
    refl(Side.A {})
}

pub fn proof_smaller_churn_wins_on_equal_status(cr_same: Bool, lex_a_le_b: Bool) -> (
    pick_serial_from_cmp(Cmp.Eq {}, cr_same, cr_same, Cmp.Lt {}, lex_a_le_b) ~= Side.A {}
) {
    Bool.induct(
        c => pick_serial_from_cmp(Cmp.Eq {}, c, c, Cmp.Lt {}, lex_a_le_b) ~= Side.A {},
        refl(Side.A {}),
        refl(Side.A {}),
        cr_same
    )
}

pub fn proof_visible_refs_rejected() -> (
    if sync_ref_allowed(RefNamespace.CustomHidden {}),
    not(sync_ref_allowed(RefNamespace.Heads {})),
    not(sync_ref_allowed(RefNamespace.Tags {})),
    not(sync_ref_allowed(RefNamespace.NonRef {})) { true } else { false } ~= true
) {
    refl(true)
}

pub fn proof_lane_requires_stage(stage_exists: Bool) -> (
    node_stage_valid(TrackKind.Lane {}, false, stage_exists) ~= false
) {
    refl(false)
}

pub fn proof_priority_strict_order() -> (
    if priority_rank(Decision.NeedsRebase {}) < priority_rank(Decision.ReadyZeroConflict {}),
    priority_rank(Decision.ReadyZeroConflict {}) < priority_rank(Decision.UnlockedPlan {}),
    priority_rank(Decision.UnlockedPlan {}) < priority_rank(Decision.BlockedByDeps {}),
    priority_rank(Decision.UnlockedPlan {}) < priority_rank(Decision.ReadyWithPeerConflict {}) { true } else { false } ~= true
) {
    refl(true)
}

# ── Pure Spore Unit Tests (`spore test`) ────────────────────────────────────

fn test_classify_node_matrix() -> Bool {
    if eq_decision(classify_node(NodeStatus.Cr {}, false, MergeBase.Clean {}, false, false), Decision.ReadyZeroConflict {}),
    eq_decision(classify_node(NodeStatus.Local {}, false, MergeBase.Unknown {}, false, false), Decision.ReadyZeroConflict {}),
    eq_decision(classify_node(NodeStatus.Cr {}, false, MergeBase.Conflict {}, true, true), Decision.NeedsRebase {}),
    eq_decision(classify_node(NodeStatus.Local {}, false, MergeBase.Clean {}, true, true), Decision.BlockedByDeps {}),
    eq_decision(classify_node(NodeStatus.Cr {}, false, MergeBase.Clean {}, false, true), Decision.ReadyWithPeerConflict {}),
    eq_decision(classify_node(NodeStatus.Cr {}, true, MergeBase.Conflict {}, true, true), Decision.Ignore {}),
    eq_decision(classify_node(NodeStatus.Merged {}, false, MergeBase.Conflict {}, true, true), Decision.Ignore {}),
    eq_decision(classify_node(NodeStatus.Preview {}, false, MergeBase.Conflict {}, true, true), Decision.Ignore {}),
    eq_decision(classify_node(NodeStatus.Plan {}, false, MergeBase.Clean {}, false, false), Decision.UnlockedPlan {}),
    eq_decision(classify_node(NodeStatus.Plan {}, false, MergeBase.Clean {}, true, false), Decision.BlockedByDeps {}),
    is_active_git_candidate(NodeStatus.Cr {}),
    is_active_git_candidate(NodeStatus.Local {}),
    not(is_active_git_candidate(NodeStatus.Plan {})),
    is_merged_status(NodeStatus.Merged {}) { true } else { false }
}

fn test_pick_serial_first_precedence() -> Bool {
    if eq_side(pick_serial_first(2, 1, false, true, 900, 1, false), Side.A {}),
    eq_side(pick_serial_first(1, 2, true, false, 1, 900, true), Side.B {}),
    eq_side(pick_serial_first(1, 1, true, false, 500, 10, false), Side.A {}),
    eq_side(pick_serial_first(1, 1, false, true, 10, 500, true), Side.B {}),
    eq_side(pick_serial_first(1, 1, true, true, 12, 200, false), Side.A {}),
    eq_side(pick_serial_first(1, 1, false, false, 200, 12, true), Side.B {}),
    eq_side(pick_serial_first(1, 1, true, true, 12, 12, true), Side.A {}),
    eq_side(pick_serial_first(1, 1, true, true, 12, 12, false), Side.B {}) { true } else { false }
}

fn test_sync_ref_and_track_stage_rules() -> Bool {
    if sync_ref_allowed(RefNamespace.CustomHidden {}),
    not(sync_ref_allowed(RefNamespace.Heads {})),
    not(sync_ref_allowed(RefNamespace.Tags {})),
    not(sync_ref_allowed(RefNamespace.NonRef {})),
    node_stage_valid(TrackKind.Lane {}, true, true),
    not(node_stage_valid(TrackKind.Lane {}, true, false)),
    not(node_stage_valid(TrackKind.Lane {}, false, true)),
    node_stage_valid(TrackKind.Band {}, false, false),
    node_stage_valid(TrackKind.Strip {}, false, false) { true } else { false }
}

fn test_verified_ready_witness() -> Bool {
    let w = VerifiedReadyMerge {
        status: NodeStatus.Cr {},
        merged_into_base: false,
        mergeable_to_base: MergeBase.Clean {},
        has_open_deps: false,
        has_peer_conflict: false,
        ready: (),
    };
    decision_is_ready(
        classify_node(w.status, w.merged_into_base, w.mergeable_to_base, w.has_open_deps, w.has_peer_conflict)
    )
}
