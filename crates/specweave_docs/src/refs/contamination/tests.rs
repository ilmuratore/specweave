use super::*;
use pretty_assertions::assert_eq;

/// Reference code under a copyleft license, as it would be in a code library.
const REFERENCE: &str = r#"/*
 * Ring the doorbell of the slot after the transfer ring has been extended and the
 * cycle bit of the link descriptor flipped, so the controller sees the new segment.
 */
static int xhci_ring_expand_and_ring(struct xhci_hcd *xhci, struct xhci_ring *ring,
                                      unsigned int slot, unsigned int endpoint)
{
    struct xhci_segment *segment = ring->last_seg;
    int index;

    for (index = 0; index < ring->num_segs; index++) {
        if (segment->trbs[TRBS_PER_SEGMENT - 1].link.control & LINK_TOGGLE)
            ring->cycle_state ^= 1;
        segment = segment->next;
    }
    writel(DB_VALUE(endpoint, 0), &xhci->dba->doorbell[slot]);
    return xhci_check_ring_state(xhci, ring, slot, endpoint) ? -EINVAL : 0;
}
"#;

/// The same function with every name changed and the comment removed.
const RENAMED: &str = r#"
static int ring_grow(struct hc *h, struct tr *r, unsigned int s, unsigned int e)
{
    struct seg *g = r->tail;
    int i;

    for (i = 0; i < r->count; i++) {
        if (g->items[ITEMS - 1].lk.ctl & TOGGLE)
            r->cycle ^= 1;
        g = g->nx;
    }
    writel(DBV(e, 0), &h->db->bell[s]);
    return check_state(h, r, s, e) ? -EINVAL : 0;
}
"#;

/// Code written from a specification: it does the same, in its own way.
const INDEPENDENT: &str = r#"
/// Rings the doorbell once the ring has a new segment.
pub fn grow_and_ring(controller: &mut Controller, ring: &mut Ring, slot: u8, endpoint: u8) -> Result<(), Error> {
    let toggles = ring.segments().filter(|segment| segment.link_toggles()).count();
    if toggles % 2 == 1 {
        ring.flip_cycle();
    }
    controller.doorbell(slot).write(Doorbell::new(endpoint));
    controller.check(ring, slot, endpoint)
}
"#;

fn file<'a>(id: &'a str, text: &'a str) -> ComparedFile<'a> {
    ComparedFile {
        id,
        text,
        prose: false,
    }
}

fn kinds(comparison: &Comparison) -> Vec<MatchKind> {
    comparison.matches.iter().map(|found| found.kind).collect()
}

#[test]
fn a_direct_copy_is_verbatim_and_points_at_the_copied_lines() {
    let copy = format!("#include \"xhci.h\"\n\n{REFERENCE}");
    let comparison = compare(
        &[file("new.c", &copy)],
        &[file("linux/xhci-ring.c", REFERENCE)],
    );
    assert_eq!(
        kinds(&comparison),
        vec![MatchKind::Verbatim, MatchKind::Comment]
    );
    let verbatim = &comparison.matches[0];
    assert_eq!((verbatim.candidate, verbatim.reference), (0, 0));
    // The copy starts two lines lower than the original: the lines differ by two at both ends.
    assert_eq!(verbatim.candidate_lines, (7, 19));
    assert_eq!(verbatim.reference_lines, (5, 17));
    assert!(verbatim.fingerprints > 5);
    assert_eq!(
        comparison.shared_names,
        vec![
            ("TRBS_PER_SEGMENT".to_string(), vec![0]),
            ("xhci_check_ring_state".to_string(), vec![0]),
            ("xhci_ring_expand_and_ring".to_string(), vec![0]),
        ]
    );
}

#[test]
fn a_copy_with_changed_names_is_renamed() {
    let comparison = compare(
        &[file("new.c", RENAMED)],
        &[file("linux/xhci-ring.c", REFERENCE)],
    );
    assert_eq!(kinds(&comparison), vec![MatchKind::Renamed]);
    // From the first line of the function to the last statement: winnowing need not cover the
    // closing brace.
    assert_eq!(comparison.matches[0].candidate_lines, (2, 13));
    assert_eq!(comparison.shared_names, vec![]);
}

#[test]
fn an_independent_implementation_shares_nothing() {
    let comparison = compare(
        &[file("ring.rs", INDEPENDENT)],
        &[file("linux/xhci-ring.c", REFERENCE)],
    );
    assert_eq!(comparison, Comparison::default());
}

#[test]
fn a_specification_that_repeats_a_comment_is_found_in_its_prose() {
    let specification = "# Doorbell\n\nAfter the ring grows: ring the doorbell of the slot after the transfer ring has been extended and the cycle bit of the link descriptor flipped.\n";
    let comparison = compare(
        &[ComparedFile {
            id: "spec.md",
            text: specification,
            prose: true,
        }],
        &[file("linux/xhci-ring.c", REFERENCE)],
    );
    assert_eq!(kinds(&comparison), vec![MatchKind::Comment]);
    assert_eq!(comparison.matches[0].candidate_lines, (3, 3));
    assert_eq!(comparison.matches[0].reference_lines, (2, 3));

    let own_words = "# Doorbell\n\nWhen the controller must see a new segment, software writes the doorbell register of the slot.\n";
    let clean = compare(
        &[ComparedFile {
            id: "spec.md",
            text: own_words,
            prose: true,
        }],
        &[file("linux/xhci-ring.c", REFERENCE)],
    );
    assert_eq!(clean, Comparison::default());
}

#[test]
fn files_shorter_than_a_run_or_with_odd_text_are_handled() {
    let odd = "char *s = \"caf\\é\"; // naïve\n/* unclosed";
    let comparison = compare(
        &[file("odd.c", odd), file("empty.c", "")],
        &[file("ref.c", REFERENCE)],
    );
    assert_eq!(comparison.matches, vec![]);
}

#[test]
fn tables_of_constants_match_nothing() {
    // Two unrelated tables: the same shape repeated, which every table of constants shares.
    let table = |name: &str, base: u32| {
        let rows: String = (0..40)
            .map(|row| {
                format!(
                    "    {{ 0x{:04x}, 0x{:02x}, {} }},\n",
                    base + row,
                    row % 7,
                    row % 3
                )
            })
            .collect();
        format!("static const struct quirk {name}[] = {{\n{rows}}};\n")
    };
    let reference = table("hda_quirks", 0x8086);
    let candidate = table("pci_ids", 0x1022);
    let comparison = compare(
        &[file("new/ids.c", &candidate)],
        &[file("ref/quirks.c", &reference)],
    );
    assert_eq!(kinds(&comparison), Vec::<MatchKind>::new());
}
