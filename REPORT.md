# Start-up facts from the same parse: a call that records and returns them

Step 1: design and measurements. Base: main 301d44dbb, release build. Host x86_64 only; nothing here ran on aarch64.
Every statement is marked [measured: how] or [read] (from the code, not run). The prototype was throwaway and is not committed. "The option" is `FrontEndOptions::static_init_facts` / `-fkiln-static-init-facts` (spec/ast.md section 25). "Entity" is one variable, all its redeclarations.

## 0. Main finding: the order, and whether the call can know it

**The facts of today are one word per variable. They hold no order, and they are the same in both files of the acceptance pair.** [measured: option on, both files, C++20: `n b a z` constant, both `v` dynamic]

**The order is decided in code generation** (`kiln_codegen/src/global_init.rs`, driven by `module.rs run_tu`). [read] It has four groups: variables with a priority; "unordered" ones (template static members, variable template specializations), each with its own entry in `llvm.global_ctors`; ordered ones, called from the one start-up function `_GLOBAL__sub_I_<file>`, whose entry comes last; and `thread_local` ones.

**The call can still know the order without running code generation.** All inputs of the order are in the finished tree (member lists, the order of the end-of-unit definitions, explicit instantiations). [read] A prototype walk that uses only the tree was compared with what code generation emits [measured: script `ordcmp.py`; each unit is run once as `-fsyntax-only` and once as `-S -emit-llvm`]:

| Input | units with start-up code | units with 2 or more in one group | variables emitted | missing from the walk | units in a different order |
|---|---|---|---|---|---|
| acceptance pair, with and without `z`, levels 22 and 19, C++17/20/23 | 24 runs | 24 | 48 | 0 | 0 |
| code generation tests (all 803) | 78 | 33 | 192 | 0 | 0 |
| conformance corpus, every 3rd of 10,554 | 176 | 76 | 491 | 0 | 0 |
| 5 large units of (h) | 1 | 1 | 25 | 0 | 0 |
| 34 further units | 6 | 6 | 62 | 0 | 0 |

Limits of that comparison:
- It covers the unordered and the ordered group. Priorities and `thread_local` were NOT compared. The prototype files a variable with a priority under "ordered" (5 such variables, all in one test).
- One mixed program was compared by hand for all four groups, level 22: an inline variable, static members of a class template (implicit and explicit instantiation), a variable template, three objects with priorities 300, 200, 300, a `thread_local`, ordinary and unnamed-namespace variables. The unordered (6) and ordered (7) variables come in the emitted order, the priorities are emitted as 200, 300, 300 (equal ones in the order of definition), and `llvm.global_ctors` lists the same entries in the same order as clang++ 22's. [measured] The finished walk must sort by priority; the prototype does not.
- The list is about ONE unit. An `Unordered` entry is usually in a comdat, so in a program of several units the linker may keep another unit's copy, which then starts with that unit. The documentation of `start_order` must say so. [read]
- Units that did not compile in this setup (mostly tests that expect an error) were not compared: 27 of the code generation tests, 1,601 of the 3,518 corpus tests.
- One thing the tree alone does not say: whether a variable that may be discarded (an `inline` or internal one, unused, without side effects) is emitted at all. Code generation decides that by use. The list therefore carries a mark "only if used". It never guesses.

Running code generation for the order instead would cost +3.5 % and +6.1 % instructions on the two all-headers units and +50 % on one real unit (FileCheck). [measured: `perf stat`, `-S -emit-llvm` against `-fsyntax-only`]

## 1. First acceptance case

Exit values: the first file 7, the second 50, with and without the last global `z`. The same for kiln at levels 22 and 19, clang++ 19 and 22, g++ 14.2 and 16.1, at C++17, 20 and 23. [measured: compiled and run]

| File | start-up list from the call's walk | order kiln emits |
|---|---|---|
| before, with or without `z` | `St<long>::v`, `St<int>::v` | the same |
| after, with or without `z` | `St<int>::v`, `St<long>::v` | the same |

Equal at levels 22 and 19 and at C++17, 20 and 23: 24 of 24 runs. [measured: `KILN_PROTO_ORDER` against `KILN_PROTO_CG`]

1. **Does the start-up list differ between the two files? Yes**, in the new list `start_order`. The list of words does not.
2. **Without `z`**: the same answer.
3. Against other compilers: clang++ 22 has the same two entries in the same order in its IR (C++20); g++ gives the same exit values. [measured]

Both `v` are static data members of a class template. The standard leaves their initialization unordered ([basic.start.dynamic]/1). **The list states the order kiln emits. It is not a promise of the program.** On this pair that order is also clang's and g++'s; over a corpus it was compared only with kiln's own output.

## 2. Answers (a) to (j)

### (a) Is the state still alive?

Yes. The library entry already keeps the finished `Sema` (`FrontEnd::sema`, used by the designator queries), and the evaluator is in the unit. [read] A parse that never calls pays nothing new. For information, the price of what is kept today, against a plain `-fsyntax-only` run that drops it [measured: `perf stat -e instructions:u`, median of 5]:

| Unit | instructions | peak memory |
|---|---|---|
| all headers, libstdc++, C++23 | +0.02 % | +0.2 MiB of 104 |
| all headers, libc++, C++23 | +0.00 % | +0.1 MiB of 109 |

One change is needed. Today the state is dropped when something in it is still pending ("not at rest"). That was so in 298 of 3,518 corpus units at level 22: 274 after a fatal error, 24 others, 2 of them without any error. With the state kept in those 24, the call's list equals the option's in all 24. [measured] So the state is to be kept in every case except after a fatal error.

Two ways to run the recording were tried:
- **On the unit itself (proposed).** Safe Rust, no copy. Needs the unit by mutable reference.
- **On a private copy of the state.** +8.0 % and +9.7 % instructions and +108 / +117 MiB on the two all-headers units; refused in the 24 units above; wrong for one variable in each of 2 units with errors. [measured] Not proposed.

### (b) Signature and answer type

`FrontEnd` holds the tree by shared reference (`pub ast: &Ast`) and `unsafe` is forbidden in the crate, so the call cannot be a method of `&FrontEnd`. A second entry hands out an owner. `run_front_end` stays as it is and becomes a wrapper of it.

```rust
/// As [`run_front_end`], with the unit itself instead of a view of it.
pub fn run_front_end_unit<R: Send>(
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    f: impl FnOnce(&mut ParsedUnit<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError>;

impl<'sm> ParsedUnit<'_, 'sm> {
    /// The unit as [`run_front_end`]'s closure sees it. Can be taken any
    /// number of times, before and after [`Self::static_init_facts`].
    pub fn front_end(&self) -> FrontEnd<'_, 'sm>;

    /// Decides how every variable of the unit is initialized and destroyed
    /// at start-up, and in which order (spec/ast.md section 25).
    ///
    /// The unit stays readable. A second call returns the first call's
    /// answer and evaluates nothing.
    ///
    /// # Errors
    /// [`StartupRefusal`] when the unit cannot be answered as a whole. A
    /// refusal is never an empty list.
    pub fn static_init_facts(&mut self) -> Result<&StaticInitFacts, StartupRefusal>;
}

/// What runs at start-up. Each list is complete for the unit.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticInitFacts {
    /// Version of the meaning of these lists ([`STATIC_INIT_FACTS_VERSION`]).
    /// Steps when a list is added or a word changes its meaning.
    pub version: u32,
    /// One row per variable, by ascending `decl`.
    pub variables: Vec<VariableStartup>,
    /// The variables that need code at start-up, in the order Kiln emits
    /// them. Where the standard leaves the order open, this is Kiln's
    /// choice, not a property of the program.
    pub start_order: Vec<StartEntry>,
    // Reserved, each a further named field with its own order:
    // `constructor` / `destructor` functions, and `section` data.
}

/// The words of one variable.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VariableStartup {
    /// The declaration that holds the initializer, else the definition.
    pub decl: DeclId,
    /// Constant, early static, dynamic, or not evaluated with the reason.
    pub init: StaticInit,
    /// Trivial, constant or registered. `None`: not decided.
    pub destruction: Option<StaticDestruction>,
}

/// One start-up action.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartEntry {
    /// As [`VariableStartup::decl`].
    pub decl: DeclId,
    /// The group. Groups run in the order of the enum's variants.
    pub phase: StartPhase,
    /// Whether the entry is certain.
    pub emission: StartEmission,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPhase {
    /// `init_priority(n)`, by ascending `n`.
    Prioritized(u32),
    /// Unordered by the standard; an entry of its own in `llvm.global_ctors`.
    Unordered,
    /// In the unit's one start-up function, in order of definition.
    Ordered,
    /// `thread_local`: at the first use in each thread, not at start-up.
    PerThread,
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartEmission {
    /// Emitted in every compile of this unit.
    Always,
    /// Emitted only if the unit's code uses the variable. Code generation
    /// decides that.
    IfUsed,
}
```

The functions with `constructor` / `destructor` and the `section` data become two further fields plus a step of `version`; the signature stays. An older client keeps compiling (`#[non_exhaustive]`). Open point for that package: a `constructor` function and a variable of the same priority share one emitted order, so its list must carry a position comparable with `start_order`.

### (c) Refusals

| Case | Call returns | Option today |
|---|---|---|
| C unit | `Err(NotCxx)` | no facts, silently [measured] |
| unit built as a prefix (precompiled header) | `Err(Prefix)` | no facts, silently [read] |
| unit cut short by a fatal error (closure called only with `call_on_cut_short`) | `Err(CutShort)` | no facts [measured: missing include] |
| unit with errors | `Err(Errors)` proposed, see question 1 | facts for the variables without errors [measured] |
| state gone | `Err(StateGone)` | cannot happen: it records during the parse |
| unit that restores a precompiled header | not reachable: the entry already refuses `-include-pch` [read]; else `Err(Restored)` | the compiler itself gives facts, restored variables included [measured] |
| unit that imports a module | answers | facts for its own and for imported variables; call equal [measured: one importer] |
| a definition whose body is missing in the image | `Err(Restored)` | not found in a run; no test exists [read] |

A single variable whose evaluation cannot finish (limit, stack, invalid initializer) is not a refusal: its row says `NotEvaluated(reason)`, as today. A variable whose initializer is still value-dependent has no row, as today.

### (d) Option on, and second call

- Option on: the words are already recorded; the call evaluates nothing, collects them and adds the order. [design; the recording skips variables that have a fact: read]
- Second call: returns the stored answer. Even without the store, running the recording again gave the same list in all 3,192 units at level 22 and 3,183 at level 19. [measured]

### (e) Diagnostics

- The evaluation is silent. One diagnostic can come from it: `sema_stack_exhausted`, when the call is made with little stack left. [read]
- Position: directly after the last diagnostic of the parse, before anything the client emits later. The same input gives the same place.
- The prototype added no diagnostic in any of the 6,375 corpus runs. [measured: diagnostics compared with the option's]
- Advice for the caller: call near the top of the closure's stack.

### (f) What the call leaves in the unit

[measured: prototype dump before and after, all 6,375 corpus runs and the libstdc++ all-headers unit]
- The syntax tree dump and the written-reference, census, coverage, extent and odr-use tables are byte-identical before and after.
- The table of constants grew in 623 (level 22) and 621 (level 19) units; all-headers libstdc++, C++20: 3,744 to 3,778 entries. No other table grew.

[read] Further traces that a dump does not show:
- Each decided variable carries its fact and may carry its evaluated value. A dump made after the call with fact printing on would show the words.
- `linkage_names` reads the facts, so its answer changes after the call, in two ways: "unknown initialization" becomes a known symbol set, and the emission of an unused discardable variable with a dynamic initializer that has side effects, or with a registered destructor, changes from "on use" to "always, retained". The second is a changed known answer, not only a filled gap. (Corrected: an earlier text of this report named only the first.)
- The evaluation can define an implicit destructor, comparison or exception specification that nothing in the unit had asked for. It never instantiates a function body. No corpus unit showed this.

So a client that digests the tree should do it before the call.

### (g) One path

- The call and the option both run `record_static_init_facts` in `kiln_sema/src/static_init_facts.rs`. Today `end_translation_unit` calls it as the parse ends; the call runs the same function on the same state later. The list and the order are then built by one function for both. [read]
- Proof: equal words, diagnostics and exit code in all 3,192 and 3,183 units (levels 22 and 19; 42,665 and 46,353 facts), of which 1,929 and 1,920 have no error. [measured]
- **The pending change that decides the facts at the declaration does not break this.** [read: its diff at d5372ec3e] There the verdict is taken at the declaration in EVERY parse and stored on the variable, option on or off; the recording at the end reads it. A call at the end therefore gives the option's answer, and nothing further has to be recorded. Its cost in every parse is that change's own. This must be re-run on the merged tree.
- The order is new code. To keep one truth, code generation's own order is checked against the walk in debug builds and in a corpus test.

### (h) Cost

Instructions, `perf stat -e instructions:u`, median of 5, against the same binary without option or call. [measured]

| Unit | base (M) | option | call, words only | recording | second pass |
|---|---|---|---|---|---|
| all headers, libstdc++, C++23 | 10,872 | +0.10 % | +0.15 % | 1.7 ms | 0.6 ms |
| all headers, libc++, C++23 | 10,161 | +0.06 % | +0.09 % | 0.9 ms | 0.3 ms |
| gtest-all | 8,784 | +0.12 % | +0.17 % | 1.5 ms | 0.3 ms |
| FileCheck | 6,518 | +0.16 % | +0.19 % | 1.3 ms | 0.3 ms |
| VirtualFileSystem | 6,536 | +0.16 % | +0.23 % | 1.3 ms | 0.3 ms |

- The option column agrees with a separate run of the unmodified main build (+0.06 to +0.16 %).
- "Call" includes writing the prototype's answer as text.
- Peak memory: within 0.5 MiB everywhere (76 to 109 MiB).
- Wall time: 2.1 to 3.2 s per unit; the columns differ from the base by -11 % to +17 % in no order, because the machine was loaded (load average about 80). No wall-time statement is possible from these runs.
- The order adds 2.7 to 6.6 ms in the prototype (medians up to 9.5 ms under load), roughly 0.1 to 0.3 % of a parse. This is time, not instructions, and the walk is not optimized. Words and order together may therefore pass +0.3 % on the libstdc++ unit; the finished head will be measured.

### (i) Test plan

1. Call against option over the whole conformance corpus and both all-headers units, levels 22 and 19: lists byte-equal.
2. `start_order` against the order in the emitted IR, over the code generation tests and the corpus, priorities and `thread_local` included.
3. The acceptance pair, with and without `z`: the two lists must differ, and each must equal the emitted order.
4. Every row of (c): the reason, and never an empty list. Includes a module importer with a missing body.
5. Second call: equal answer, and a counter of evaluations that does not move. Call with the option on: the same counter at zero.
6. The unit read after the call: dump and tables unchanged, a diagnostic emitted by the client afterwards comes after the call's own.
7. A planted difference must make tests 1 and 2 fail.

### (j) Time

My own estimate: about 5 hours to a finished head after a GO. About 1 hour is writing code, tests and spec; the rest is builds, both corpus sweeps, the gates and one round of fixes on a loaded machine. Merging the pending change to the facts, if it lands first, adds about 1 hour.

## 3. Sizing, no code

### 3.1 Where a specialization was first instantiated from

Partly held. [read] Every parse records `SpecInfo::point_of_instantiation: Loc` for a specialization and `MemberSpecInfo::point_of_instantiation: Loc` for a member of one (`kiln_ast/src/templates.rs`).
- **It is missing in exactly the case of this pair.** When overload resolution completes the class while trying a candidate, the field stays empty: in the "after" file `K<int>` has no place, in the "before" file it has line 13, column 9. [measured: prototype dump] In large units this is rare: 13 to 33 of 1,843 to 6,585 implicitly completed specializations (0.4 to 0.7 %).
- For a use inside another template the place is the line in that template's text, the same for all its specializations.
- The entity that asked (which type, which field) is not kept. It is known only while the parse runs.

Filling the missing place means passing the call's location into the conversion trial: no new storage, but about ten call sites, and two diagnostic notes that have no location today get clang's: "implicit instantiation first required here" and "in instantiation of template class ... requested here". [measured: two small files, levels 22 and 19, against clang++ 22] Naming the requester means storing one id per specialization in every parse: 4 bytes each, under 35 KB on the units measured. [estimate]

### 3.2 Can the row of a resolved call name the candidates ADL added and resolution rejected?

Not today; possible. In both files the row of `touch(...)` lists only the winner's route, and the rows are equal apart from names and places. [measured] During resolution each candidate carries whether only ADL found it, whether it is viable and why not (`Candidate::adl_only`, `viable`, `failure`). [read] The information is dropped once the winner is chosen. Naming the rejected ones needs a side table that is filled only when written references are recorded, so its cost with them off is zero. The number of such candidates in real units was not counted; operators in large units could make it large, so count before deciding.

### 3.3 A second list: specializations in order of first instantiation

**Size.** [measured: prototype count]

| Unit | class and variable specializations | implicitly completed classes | completed without a place |
|---|---|---|---|
| all headers, libstdc++, C++23 | 6,988 | 4,502 | 18 |
| all headers, libc++, C++23 | 3,318 | 1,843 | 13 |
| gtest-all | 6,833 | 5,777 | 33 |
| FileCheck | 7,708 | 6,360 | 24 |
| VirtualFileSystem | 8,092 | 6,585 | 26 |

At 12 bytes a row that is under 100 KB, only when asked for. [estimate]

**Cost with the call off.** Zero for the order in which classes were completed: `DeclArena::completed_records` holds it already. [read] Not zero for two things, which would have to be recorded in every parse: the missing places of 3.1, and an exact order of variable specializations relative to classes.

**Can the start-up list be derived from it? No.** Three reasons [read]:
- A static member starts in the order in which its definition was asked for, not in the order in which its class was completed.
- Ordinary variables, priorities and explicit instantiations are not in that list or follow other rules.
- Whether an initializer is constant is not in it.

**The second pair (constant pointer, friend `flag`):**

1. Exit values [measured: levels 22 and 19, C++11 and C++20]:

| Compiler | before | after |
|---|---|---|
| clang++ 19 and 22, g++ 14.2 and 16.1 | 7 | 50 |
| **kiln, main** | **50** | 50 |
| kiln, a build of the pending change to the facts | 7 | 50 |

**Main has a defect here.** It evaluates the initializer of `pf` as the unit ends, when `flag` is already defined. The pending change that decides at the declaration corrects it. The exit values were repeated with a build of that branch at 83f6c2f1c, whose compiler code is that of its newest commit e349430a7: 7 and 50. [measured, levels 22 and 19]

2. Would the list differ?
- **As a bare sequence, no**: `Tag`, `E`, `K<int>` in both files. [measured]
- **With places, yes**: line 13 in "before", empty today in "after".
- **Inside one top-level declaration**, tried with everything in one namespace block, and with three declarators in one declaration. clang and g++ still give 7 and 50, and `completed_records` with `top_level_ends` cannot tell the two files apart.
- The declaration ids can, in both variants: the members of `K<int>` are created after `pf` in "before" and before `pf` in "after" (ids 43 and 37; 42 and 45 in the block variant). [measured] A list that gives, for each completion, its position among the declaration ids would order it there.
- They cannot order a completion inside ONE expression: with the completion in the initializer of `pf` itself, both files look alike. There clang and g++ already disagree on "before" (7 and 50).

3. A conforming compiler may differ from kiln here, so the list is kiln's order and not a fact of the program: "it is unspecified whether that instantiation actually takes place" when overload resolution can choose without it ([temp.inst]/9, N4861). [temp.point]/4 fixes where the point of instantiation of a class is, not whether a rejected candidate causes one.

## 4. Questions that need a ruling

1. **A unit with errors**: refuse, or answer for the variables without errors, as the option does? Proposed: refuse. A partial list looks complete. The option keeps its behaviour, so test 1 compares only units without errors through the public call.
2. **The new entry `run_front_end_unit` with `ParsedUnit`**: accepted? The client changes one call, and reads through `unit.front_end()`.
3. **The mark `IfUsed`**: accepted, instead of running code generation for certainty (+3.5 to +50 %)?
4. **`linkage_names` after the call** answers differently from before it (2 (f)). Hide the facts from it (now proposed), or accept and document? Hiding: before it returns, the call writes back the fact bits and the evaluated value of every variable it touched, so every reader sees the unit as before; the answer then has to carry each constant's value in its row. About 60 lines and a test.
5. **Landing order** with the pending change to the facts: either works; landing this one second avoids a repeat of the corpus comparison.

## 5. Public-text draft

> **Added**: `run_front_end_unit` gives a library client the parsed unit itself. `ParsedUnit::static_init_facts` decides, after the parse, how each variable is initialized and destroyed, and returns it with the order in which the start-up code runs. The unit stays readable. The words equal those of `-fkiln-static-init-facts`. The call refuses, with a reason, a unit it cannot answer as a whole.
