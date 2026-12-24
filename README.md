Stopped after the measurements of step 1, before any product code: only the counting tools exist (`tool-*.rs`, built as examples of `kiln_driver`), and the query itself is not started.

# WP-5890: what a unit emits, as one record for a tooling client

All figures: main 27ffcc88e, level 22 unless said, x86_64. "20 LLVM units" are every 21st of 429 units.

## The set of entries, as agreed

1. Every function, variable and vtable group the unit defines.
2. Of the entities it does NOT define, those it odr-uses, by one rule that does not look at the object:
   - direct uses (named, implicit, default argument, default member initializer, reflection), instantiated bodies included;
   - every non-pure virtual member function ([basic.def.odr]);
   - a class's MEMBER `operator new` / `operator delete` when the unit defines a constructor or destructor of the class;
   - the vtable group (construction or destruction of a class whose key function is elsewhere) and the typeinfo
     (`typeid`, `dynamic_cast`, throw, catch).
3. Declarations with the attribute bit.

Out: replaceable global allocation functions that no direct use names, and names that stand only in a template's pattern.
Named limit, no entry: LLVM intrinsics, runtime support, `__cxxabiv1` vtables, library calls a builtin becomes.

## Decided about the bit

A written attribute on a friend or block-scope redeclaration. Places: `written`, `templated_body`, `instantiation`.
`instantiation` is computed from the PATTERN's written attributes, never from the copy: visibility stays on the pattern on
purpose, and a block-scope `asm` label goes to the entity. An attribute on a friend that names a specialization belongs to
that friend's own node. The record is the last call on a unit; a query after it must fail with an error, and its content
must not depend on earlier read-only queries.

## Measured

- Definitions: 5,623,618 with linkage in 429 units, 0 missing against the modules (`tool-count.py`).
- Undefined symbols of 20 LLVM units, 936 (`result-miss270.txt`): 500 direct uses; 260 members with a body under an explicit
  instantiation declaration; 144 in the named limit; 23 vtables and 9 typeinfo that kiln's odr-use record has no entry for.
- Entries of the 20 units (`result-split-*.txt`, the same at 22 and 19): 5,757 direct, 3,001 only virtual, 18 only member
  allocation, 103 only global allocation (out), 10 only in a pattern (out).
- The bit: 0 of 419 LLVM units; only `visibility` on friend functions in libc++, and one friend in gmock
  (`result-n-hdrall.txt`, `result-n-real429.txt`).
- Variables and start-up functions against clang 22: the same in 429 units (`result-sv-real429.txt`).

## Not done

- Whether kiln's record of virtual functions is complete. `tool-virt-clang.cpp` (needs clang's development headers) and
  `tool-emit_virt.rs` list both sides, `tool-virtcmp.py` compares them. The comparison was stopped before it had a result.
  On the one small program tried (`alloc-v1.cpp`: overriders without `virtual`, implicit destructors, members of a class
  template, local classes) both list the same 19 functions.
- Vtable group and typeinfo rule: sources would be Sema's set of used vtables and the typeinfo demands of the linkage names.
- The undefined set at level 19, in header units and against clang's objects; the cost of the query.

## Files

`client-*` the client's programs and design; `spec-friend-*`, `bit-forms.cpp`, `inst-*`, `attr-*` attribute forms; `alloc-*`
allocation functions; `implicit.cpp`, `undef-forms.cpp`, `reach-*`, `closure-*`, `redecl-in-template.cpp` forms of use;
`tool-*` the counting tools; `result-*` their output. In them KILN, PROBES, SRC and WORK stand for directories.
