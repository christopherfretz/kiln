WP-5687: the start-up facts of a parsed unit, from the same parse

## What it adds

A library client that reads kiln's tree can learn, after the parse and without having asked before it, how each variable of static or thread storage is initialized and destroyed, and in which order kiln starts those that need code.

```rust
run_front_end_unit(argv0, command_line, options, |unit: ParsedUnit<'_, '_>| {
    let digest = read(&unit.front_end());        // the view run_front_end gives
    let facts = unit.into_static_init_facts();   // Result<StaticInitFacts, StartupRefusal>
    (digest, facts)
})
```

- `StaticInitFacts { version, variables, start_order }` is owned and `Send`. `variables` has one row per variable (what `-fkiln-static-init-facts` records). `start_order` lists the variables that need code at start-up, each with its group (`Prioritized(n)`, `Unordered`, `Ordered`, `PerThread`) and whether the object code holds it (`Always`, `IfUsed`, `Undecided`).
- **The call uses the unit up.** Deciding the facts can add constants and implicit special members to the unit, so a read after the call does not compile. Digest the tree before the call.
- **It fails closed.** `StartupRefusal` says why a unit has no answer: `NotCxx`, `Prefix`, `CutShort`, `Errors`, `Restored`, `StateGone`. A refusal is never an empty list.
- **One recording.** The call runs the recording the option runs at the end of the parse, on the state kept from it. With the option on nothing is evaluated.
- **One set of rules for the order.** Code generation now takes a variable's group, its priority and whether a discardable one must be emitted from the same functions the list is made with (`kiln_abi::startup`). With `KILN_STATIC_INIT_FACTS=1`, or in a debug build that records the facts, it also compares the order it emits with the list; a difference is an error.

The limits of the order are in the doc comment of `start_order` and in spec/ast.md §25.7: it is kiln's choice where the standard leaves the order open; it is about one unit; an `Unordered` entry is usually in a comdat, so the linker may keep another unit's copy; `IfUsed` is decided by code generation; discardable entries of one priority and thread-local ones stand after the others; imported modules' initializers and `constructor` functions are not listed.

**Example.** Two programs that differ only in the name of a namespace, which decides whether a rejected overload candidate instantiates a class first, start two unordered variables in opposite order and exit with 7 and 50. The words of the variables are the same in both; `start_order` differs, and each list is the order of the emitted IR.

## Changed answers

None. No option, diagnostic, dump, IR or file format changes. `StaticDestructors` moved from `kiln_codegen` to `kiln_abi` and is re-exported from its old place.

Public API added: `front_end::{run_front_end_unit, ParsedUnit, StaticInitFacts, VariableStartup, StartEntry, StartPhase, StartEmission, StartupRefusal, STATIC_INIT_FACTS_VERSION}`; `kiln_abi::startup`; `FinishedSema::{is_at_rest, record_static_init_facts}`; `CodegenOptions::check_start_order`.

## Format steps

None: no snapshotted field is added or moved (`format_record` passes), and the module image is not touched. This change records nothing in a file, so a stale file cannot hold a wrong answer of it. Checked all the same with files written by main and by the WP-5584 build and read by this head under the same path, at 22 and 19: AST dump with the facts and IR through a precompiled header, a replayed module and a declaration image are the ones this head's own files give (main's header is refused by WP-5584's identity line), the library call gives the same list over the module and the image whoever wrote them, and the dump and the IR through a precompiled header are those of the text.

## Cost

Release build, `perf stat -e instructions:u`, median of 5, x86_64, level 22. "Off" compares kiln with the WP-5584 build this lands on (`kiln++ -fsyntax-only`); the other columns compare the library entry with itself.

| unit | a parse that does not ask | the option on | the call | the option on, then the call |
|---|---|---|---|---|
| all headers, C++23, libstdc++ | +0.02 % | +0.08 % | +0.13 % | +0.12 % |
| all headers, C++23, libc++ | +0.01 % | +0.06 % | +0.10 % | +0.09 % |
| a test framework in one file | 0.00 % | +0.06 % | +0.19 % | +0.19 % |
| a pattern-matching tool | +0.01 % | +0.06 % | +0.12 % | +0.11 % |
| a file-system library | +0.01 % | +0.07 % | +0.13 % | +0.10 % |

Peak memory: +0.8 to +1.0 MiB for a parse that does not ask in the executable (76 to 110 MiB), and within 0.4 MiB between the library modes. Wall time is not given: the machine was loaded.

