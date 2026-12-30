use super::*;
use pretty_assertions::assert_eq;

/// The pieces as `(kind, name, first line, last line)`, to compare in one line each.
fn pieces(language: Language, text: &str) -> Vec<(&'static str, Option<String>, u32, u32)> {
    chunks(language, text)
        .into_iter()
        .map(|chunk| (chunk.kind, chunk.name, chunk.start_line, chunk.end_line))
        .collect()
}

fn named(
    kind: &'static str,
    name: &str,
    start: u32,
    end: u32,
) -> (&'static str, Option<String>, u32, u32) {
    (kind, Some(name.to_string()), start, end)
}

fn lines(start: u32, end: u32) -> (&'static str, Option<String>, u32, u32) {
    ("lines", None, start, end)
}

#[test]
fn languages_come_from_the_extension() {
    assert_eq!(Language::of("drivers/usb/xhci.c"), Language::C);
    assert_eq!(Language::of("include/xhci.h"), Language::C);
    assert_eq!(Language::of("src/lib.rs"), Language::Rust);
    assert_eq!(Language::of("Makefile"), Language::Other);
    assert_eq!(Language::of("entry.S"), Language::Asm);
    assert_eq!(Language::of("boot/start.s"), Language::Asm);
    assert_eq!(Language::of("x86/trampoline.asm"), Language::Asm);
    assert_eq!(
        Language::of("common/lib/spinup.asm_uefi_x86_64"),
        Language::Asm
    );
}

#[test]
fn c_files_are_split_into_functions_types_macros_and_declarations() {
    let text = "\
#include <stdint.h>

#define XHCI_MAX_SLOTS 255
#define XHCI_PORT(n) (0x400 + (n) * 0x10)

/* The ring of a slot. */
struct xhci_ring {
    uint32_t cycle;
};

typedef struct xhci_ring xhci_ring_t;

enum trb_type { TRB_NORMAL = 1, TRB_LINK = 6 };

static const int xhci_quirks[] = { 1, 2, 3 };

int xhci_ring_alloc(struct xhci_ring *ring, int (*callback)(void));

// Allocates the ring.
// Returns zero on success.
int
xhci_ring_alloc(struct xhci_ring *ring, int (*callback)(void))
{
    ring->cycle = 1;
    return 0;
}

#ifdef CONFIG_DEBUG
static void *xhci_dump(void)
{
    return 0;
}
#endif
";
    assert_eq!(
        pieces(Language::C, text),
        vec![
            lines(1, 1),
            named("macro", "XHCI_MAX_SLOTS", 3, 3),
            named("macro", "XHCI_PORT", 4, 4),
            named("struct", "xhci_ring", 6, 9),
            named("typedef", "xhci_ring_t", 11, 11),
            named("enum", "trb_type", 13, 13),
            named("declaration", "xhci_quirks", 15, 15),
            named("declaration", "xhci_ring_alloc", 17, 17),
            named("function", "xhci_ring_alloc", 19, 26),
            lines(28, 28),
            named("function", "xhci_dump", 29, 32),
            lines(33, 33),
        ]
    );
}

#[test]
fn rust_files_are_split_into_items_with_methods_named_after_their_type() {
    let text = "\
use std::fmt;

/// A transfer ring.
#[derive(Debug)]
pub struct Ring {
    cycle: bool,
}

impl Ring {
    /// Makes an empty ring.
    pub fn new() -> Self {
        Self { cycle: true }
    }

    fn toggle(&mut self) {
        self.cycle = !self.cycle;
    }
}

const MAX_SLOTS: usize = 255;

macro_rules! trb {
    () => {};
}

mod registers {
    pub fn read() {}
}
";
    assert_eq!(
        pieces(Language::Rust, text),
        vec![
            lines(1, 1),
            named("struct", "Ring", 3, 7),
            // The lines of `impl` and `mod` around their items are pieces of their own.
            lines(9, 9),
            named("function", "Ring::new", 10, 13),
            named("function", "Ring::toggle", 15, 17),
            lines(18, 18),
            named("const", "MAX_SLOTS", 20, 20),
            named("macro", "trb", 22, 24),
            lines(26, 26),
            named("function", "registers::read", 27, 27),
            lines(28, 28),
        ]
    );
}

#[test]
fn other_files_and_long_gaps_are_runs_of_at_most_sixty_lines_without_blank_ends() {
    let mut text = String::from("\n\n");
    for line in 1..=130 {
        text.push_str(&format!("line {line}\n"));
    }
    text.push_str("\n\n");
    assert_eq!(
        pieces(Language::Other, &text),
        vec![lines(3, 62), lines(63, 122), lines(123, 132)]
    );
    assert_eq!(pieces(Language::Other, "\n  \n\n"), vec![]);
    assert_eq!(pieces(Language::C, ""), vec![]);
}

#[test]
fn every_line_with_text_is_in_exactly_one_piece() {
    let text = "\
int a;
/* broken { */
int f( {
int g(void) { return 1; }
#define X 1
";
    let chunks = chunks(Language::C, text);
    for (number, line) in (1..).zip(text.lines()) {
        let holders = chunks
            .iter()
            .filter(|chunk| chunk.start_line <= number && number <= chunk.end_line)
            .count();
        let expected = usize::from(!line.trim().is_empty());
        assert_eq!(holders, expected, "line {number}: {line:?} in {chunks:?}");
    }
}

#[test]
fn camel_case_identifiers_give_their_words() {
    assert_eq!(
        identifier_words("Status = XhcCreateUsbHc (USBHCI2Status, xhci_ring_alloc);"),
        "xhc create usb hc usbhci2 status"
    );
    assert_eq!(identifier_words("plain words only"), "");
    // Each identifier gives its words once.
    assert_eq!(identifier_words("getValue(); getValue();"), "get value");
}

#[test]
fn gnu_assembly_is_split_at_global_labels_and_macros() {
    let text = "\
#include <asm.h>
\t.text

/* Jumps to the kernel. */
\t.globl\tenter_kernel
enter_kernel:
\tmovq\t%rdi, %cr3
.Lloop:
\tjmp\t.Lloop

\t.macro SAVE reg
\tpushq \\reg
\t.endm
1:\tret
";
    assert_eq!(
        pieces(Language::Asm, text),
        vec![
            lines(1, 2),
            named("label", "enter_kernel", 4, 9),
            named("macro", "SAVE", 11, 14),
        ]
    );
}

#[test]
fn nasm_and_masm_symbols_are_found_too() {
    let text = "\
bits 64
section .text

; Sets CR4 from the prepared value.
global spinup
spinup:
    mov cr4, rdi
.done:
    ret

%macro PUSH_ALL 0
    push rax
%endmacro

setup PROC
    ret
setup ENDP
";
    assert_eq!(
        pieces(Language::Asm, text),
        vec![
            lines(1, 2),
            named("label", "spinup", 4, 9),
            named("macro", "PUSH_ALL", 11, 13),
            named("label", "setup", 15, 17),
        ]
    );
}
