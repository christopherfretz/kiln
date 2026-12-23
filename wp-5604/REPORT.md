# WP-5604 step 1: per-unit start-up summary

Prototype: branch `proto/wp-5604`, head 72f5ce3bc95e1adfee49605ab8591068ada28b9f, base main 15068a2d8. Not for landing.
Host x86_64 Linux; every run pins `--target=x86_64-unknown-linux-gnu`. No aarch64 target or host run was made.
Binaries: release builds. Agreement, cost and byte-identity ran on commit 0dd824ba7; the head only adds a check mode (section d).

## Result in one paragraph
No stop value is hit on a real unit. On the all-headers unit (all standard headers, libstdc++ and libc++, C++17/20/23) no variable ends
UNDECIDED and both bits read false in all six configurations, which is what clang's IR says. The summary costs +0.04 to +0.42 %
instructions and at most +0.49 % peak memory on 34 units. Its verdicts equal the full option's on every variable of every unit compared.
It omits a start-up action on 7 probe programs, all through the known hole (WP-5584). Some synthetic units do exceed a stop value; they
are listed in (b) and need a ruling. Wall time is NOT measured yet (needs a quiet window).

## (e) Invocation
    kiln++ -fsyntax-only -fkiln-dump-startup-summary <the unit's flags> unit.cpp
prints one line on standard output, for example
    startup-summary instantiated_startup=0 two_startup_actions=0 undecided=0 undecided_instantiated=0 actions=0 actions_instantiated=0 variables=2754 instantiated=1621 unevaluated=30 evaluated=1 destructions=0 opaque=0
`undecided` is the count asked for. `opaque=1`: an imported module unit is in the unit, both bits forced true.
The flag only prints; the computation runs in every parse. Environment switches (prototype only):
KILN_STARTUP_SUMMARY=0 off; KILN_STARTUP_TRACE=1 one line per variable on stderr; KILN_STARTUP_CHECK=1 AST fingerprint before/after;
KILN_STARTUP_LARGE / _STEPS / _BYTES caps; KILN_STARTUP_RESET=0, KILN_STARTUP_CHEAP=0 to measure the design without two of its parts.
With `-fkiln-static-init-facts` as well, the line and the trace are built from the option's recorded facts: that is the comparison in (c).
The accessor is `ParsedTu::startup_summary` (the parse result, not `Ast`). `None`: C, a PCH prefix being written, or switched off.

## (a) What the option computes, what the bits need, how many are undecided
The full option (reading of `static_init_facts.rs`): one pass at the end of the unit, after pending instantiations. For every definition
of static or thread storage, static locals included, it reuses the evaluation the parse left, else evaluates the initializer, then
evaluates the destruction where the type needs one. What it leaves behind, and what a comparison of two parses can see:
  - it WRITES THE EVALUATION RECORD of the variable (`begin_eval` / `finish_eval`, and the rejected-read flags): a variable the ordinary
    parse leaves "not evaluated" becomes "value" or "not constant". This is the `eval` difference the client speaks of;
  - it adds constants to the AST's constant store, values to lifetime-extended temporaries, the fact bits, cached layouts and
    subobject graphs, and may define implicit members.
The summary writes none of these. It runs last in the parse, on an evaluator of its own that is dropped, over an interface that refuses to
instantiate, define, complete or look up (a refusal makes the variable UNDECIDED). Constants and temporary values it creates are taken back.
It skips static locals, and evaluates only what cannot be decided by reuse, by "no initializer and nothing to destroy", by a
user-provided non-constexpr destructor (an action), or by the initializer's form (literals, addresses, in-range integer arithmetic).

All-headers unit, one line per configuration. "not evaluated" = the parse had no evaluation; "evaluated" = the summary had to run one.
  configuration        variables  instantiated  not evaluated  evaluated  UNDECIDED  (a)  (b)
  C++17 libstdc++            816           114             29          0          0  false false
  C++17 libc++               475           327              0          0          0  false false
  C++20 libstdc++           2431          1433             30          1          0  false false
  C++20 libc++              1243           839              0          0          0  false false
  C++23 libstdc++           2754          1621             30          1          0  false false
  C++23 libc++              1514          1058              0          0          0  false false
(The 29 are `std::placeholders::_1` to `_29`; the 30th is `coroutine_handle<noop_coroutine_promise>::_S_fr`.)
214 ordinary units (142 LLVM 19 lib/Support, 72 others: TableGen, FileCheck, Demangle, googletest, googlemock, benchmark): 166887 variables,
35202 instantiated, 5512 not evaluated, 154 evaluated by the summary, 0 undecided. (a) is true on 0 of 214, (b) on 12 of 214.
Conformance corpus (10554 files): 2615 undecided, all but 15 in units that have errors. The 15 in units that compile: 14 variables with
flexible-array-member elements (4 tests) and 1 invalid declaration. The option leaves the same variables "not evaluated".
The refusal path (needs an instantiation or definition) was never taken, in any unit; it is therefore untested.

## (b) Cost
INSTRUCTION COUNTS (`perf stat -e instructions:u`), not wall time; median of 5 interleaved runs, on against KILN_STARTUP_SUMMARY=0;
peak = maximum resident size, median of 5. The host was busy; neither number depends much on load.
  unit                                  off     delta     peak off    delta
  allstd-17-libstdc++                  6.629G   +0.06 %     77.7 MiB   +0.00 %
  allstd-17-libc++                     6.682G   +0.04 %     85.8 MiB   -0.00 %
  allstd-20-libstdc++                  9.952G   +0.09 %    100.0 MiB   +0.05 %
  allstd-20-libc++                     9.091G   +0.06 %     98.5 MiB   +0.03 %
  allstd-23-libstdc++                 10.873G   +0.10 %    104.2 MiB   +0.31 %
  allstd-23-libc++                    10.162G   +0.05 %    109.6 MiB   +0.01 %
  3p-gmock-all                         7.326G   +0.07 %     84.8 MiB   -0.00 %
  3p-gtest-all                         8.784G   +0.07 %     90.4 MiB   +0.16 %
  FileCheck-FileCheck                  6.518G   +0.09 %     75.9 MiB   +0.33 %
  FileCheck-FileCheck-2                6.034G   +0.13 %     77.4 MiB   -0.30 %
  TableGen-Main                        6.510G   +0.10 %     77.6 MiB   -0.07 %
  TableGen-TableGen                    4.982G   +0.11 %     66.2 MiB   -0.28 %
  TableGen-TableGenBackend             4.808G   +0.13 %     64.2 MiB   +0.37 %
  TableGen-TableGenBackendSkeleton     4.772G   +0.10 %     64.3 MiB   +0.30 %
  UnicodeNameToCodepointGenerated      4.897G   +0.42 %     52.4 MiB   +0.45 %
  APFloat                              4.239G   +0.09 %     57.8 MiB   +0.43 %
  VirtualFileSystem                    6.536G   +0.09 %     76.9 MiB   -0.32 %
  APInt                                3.724G   +0.12 %     58.2 MiB   -0.03 %
  CommandLine                          6.051G   +0.10 %     71.9 MiB   +0.37 %
  YAMLParser                           4.201G   +0.08 %     60.3 MiB   +0.23 %
  KnownBits                            2.655G   +0.12 %     48.5 MiB   +0.49 %
  Path                                 4.172G   +0.09 %     60.2 MiB   +0.38 %
  xxhash                               2.520G   +0.10 %     47.9 MiB   +0.01 %
  Z3Solver                             3.120G   +0.10 %     52.0 MiB   -0.44 %
  raw_ostream                          3.889G   +0.09 %     58.0 MiB   +0.00 %
  YAMLTraits                           4.427G   +0.10 %     61.4 MiB   +0.08 %
  Unicode                              2.631G   +0.09 %     48.5 MiB   +0.00 %
  ConvertUTF                           0.940G   +0.06 %     35.2 MiB   +0.00 %
  JSON                                 5.128G   +0.09 %     70.3 MiB   -0.09 %
  MemoryBuffer                         3.839G   +0.11 %     59.3 MiB   -0.01 %
  SourceMgr                            3.235G   +0.09 %     53.4 MiB   +0.02 %
  APFixedPoint                         3.626G   +0.10 %     58.0 MiB   +0.01 %
  StringRef                            3.518G   +0.10 %     54.8 MiB   +0.34 %
  ARMAttributeParser                   5.578G   +0.09 %     73.0 MiB   +0.01 %
Worst: +0.42 % instructions (a generated 1.6 MB source holding one byte table), +0.49 % peak (KnownBits, noise level). 72 units (8 of them also above) on the first prototype
binary (commit a47f31dcc): worst +0.19 % instructions, +0.68 % peak.

The option's 16 % peak shape. I do not have the client's unit. Both guesses reproduce the effect in synthetic units: long constant arrays that
the parse does not evaluate, and many instantiated members with initializers. Synthetic units, one run each; "option" is `-fkiln-static-init-facts` with the summary off:
  unit                                                             summary insn / peak     option insn / peak
  300000 unsigned literals in one array                               +0.4 % /  -0.7 %      +15.0 % / +53.2 %
  80000 {"name", int, int} rows                                       +0.6 % /  -1.2 %      +19.2 % / +36.2 %
  300000 elements `literal + enumerator`                              +0.3 % /  +0.3 %       +1.6 % / +51.6 %
  80000 elements through a constexpr constructor                      +0.0 % /  -1.4 %      +18.3 % / +31.6 %   UNDECIDED by the list cap
  5000 instantiated `int[64]` members                                 +3.1 % /  +0.0 %      +21.8 % / +85.8 %   just over 3 % in instructions
  20000 instantiated inline `int[16]` members                         +2.8 % /  +0.3 %      +15.8 % / +35.6 %
  20000 instantiated `int` members                                    +3.2 % /  -0.1 %       +9.4 % / +11.5 %   just over 3 % in instructions
  20000 instantiated members of a literal class, constexpr ctor      +11.2 % /  +2.2 %      +10.5 % / +19.6 %   over 3 % in instructions
  50 tables of 256 computed by a constexpr function                  +11.9 % /  +1.3 %      +11.8 % /  +1.9 %   over 3 % in instructions
  1 variable whose constexpr call runs 400000 loop steps             +22.2 % /  +0.0 %      +22.2 % /  +0.0 %   over 3 % in instructions
  1 variable of 4 MB from a constexpr call                            +3.6 % / +46.8 %       +3.6 % / +25.0 %   over both
So the summary avoids the memory of the array and member shapes. Three things do it: the check by form, dropping the evaluator and its
constants every 512 evaluations or 256 KiB, and a cap (a list of more than 4096 elements that needs an evaluation is UNDECIDED).
The last four rows are what clearly remains (instructions stand in for wall time here; the 3 % value is for wall). With KILN_STARTUP_STEPS=5000 KILN_STARTUP_BYTES=262144 the 400000-step unit falls to +0.6 % and the
4 MB unit to +9.1 % peak, each at the price of one UNDECIDED variable; the constructor and 50-table units do not move (+11.2 %, +11.9 %).
Only a cap on the unit's TOTAL evaluation work would bound those two. That cap is not built.

Wall time: `wall.sh` runs both all-headers units in three standards and 28 ordinary units, 5 interleaved rounds, one process at a time.
One round took 98 s on the busy host, so at most about 8 minutes for five. The quiet window must hold all three cargo locks.

## (c) Agreement
Against the full option (bits, and verdict of every variable), kiln at the default level:
  units                           variables   verdicts that differ   units whose bits differ
  all-headers, 6 configurations        9233                      0                         0
  142 lib/Support units              108009                      0                         0
  72 other units                      58878                      0                         0
  537 probe programs                   2506                      0                         0
  10554 conformance files            133808                      0                         0
  the same with -fclang-compat=19    145698                      0                         0
  6997 of the files again as C++26    71569                         0                         0
There is no case of undecided turning a false into a true. Three `import std` tests look at a different SET of variables with the option on
(1878 against 1919, 2032 against 2072, 1247 against 2492); both bits are true there in any case, because of the imported unit. I did not look into why.
An earlier prototype read 14 variables initialized with the address of an escalated immediate function, or similar, as empty where the option
says dynamic, all in units with errors; fixed before the numbers above.

Against clang 19 and clang 22 at -O0 (count of `__cxx_global_var_init*` functions; the two versions agree on every unit; a call is named by its comdat, guard or stored-to object.
18 calls in TableGen and FileCheck units could not be named; none has a comdat or guard, so none is an instantiated variable):
  220 ordinary and all-headers units: both bits equal the IR on all 220 ((0,0) on 208, (0,1) on 12). No ordinary unit has (a) true, so
  the true side of (a) is checked only on the probe programs.
  537 probe programs: 521 equal; 9 read more than the IR; 7 read LESS.
The 9: 8 x `client2/da_defarg_only_*`, `client2/da_nsdmi_only_*`, and `coord/dn.cpp`. A default argument or default member initializer that is never used
names the variable. Kiln has the definition and says dynamic, clang emits none:
    inline int n=0; inline int next(){return ++n;}
    template<int I> int vt = next();
    int a=next();  int w(int x=vt<1>);  int main(){ return a*16; }
The 7 (unsafe direction), all the hole of WP-5584, a function that becomes usable in constants after the variable:
  `client3/iu_late_plain` pre and post, `client3/iu_late_const` post: bit (b) false, clang 2 calls (`early`, `late`);
  `client8/late_constexpr_const` and `late_constexpr_const_ctl`, pre and post: bit (b) false, clang 2 calls (`X<int>::m`, `X<long>::m`).
The option gives the same wrong facts.

WP-5584's programs (-std=c++20; clang 19 = clang 22):
  program 1:  constexpr int f(); int v = f(); constexpr int f() { return 1; } int main() { return v; }
      kiln (a)=0 (b)=0, 0 actions; clang 1 call (`v`). Both bits are right by luck; the variable's fact is not.
  program 2:  struct Tag { friend constexpr int flag(Tag); };
              template <class T> struct Inj { friend constexpr int flag(Tag) { return 1; } };
              extern int late; int look() { return late; }
              int early = look(); int late = flag(Tag{}); int z = sizeof(Inj<int>);
              int main() { return early == 0 ? 7 : 50; }
      kiln (a)=0 (b)=0, 1 action; clang 2 calls (`early`, `late`). (b) is WRONG.
  program 1, instantiated (T = `constexpr int f(int);` before, `constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }` after the use):
      form                                                                                    kiln (a) (b)   clang's calls
      template<class T> int m = f(T());        int x = m<int>;                                   0   0       x            right
      template<class T> const int m = f(T());  int x = m<int>;                                   0   0       m<int>, x    (a) and (b) WRONG
      struct X{static int m;}; int X<T>::m=f(T());   int x = X<int>::m;                          0   0       x            right
      the same with `static const int m`                                                         0   0       X<int>::m, x (a) and (b) WRONG
      the same with `static inline int m`                                                        0   0       x            right
      template struct X<int>;  (explicit instantiation before f's body)                          0   0       X<int>::m    (a) WRONG
      template int m<int>;     (the same for the variable template)                              0   0       m<int>       (a) WRONG
      template<> int X<int>::m=f(0);                                                             0   0       X<int>::m    right: not instantiated
      (`struct X` stands for `template<class T> struct X`; each program's main returns the variable.)
      This fits clang deciding an implicitly instantiated non-const variable at the end of the unit, where f has its body.
Bit (a) is wrong in four of the eight forms: the package must not land before WP-5584.

What counts as one action: one VARIABLE. clang 19 and 22 put constructor and `__cxa_atexit` of one variable into one `__cxx_global_var_init`
(`struct E{E();~E();int a;}; E e;`), g++ 14 puts all of a unit's into one function; in none of the three outputs does another variable's work stand between the two.
An explicit specialization is not "instantiated" (`template<> int X<int>::m = f(0);`), as the brief says.

## (d) Hard rule 1, checked mechanically
Main 15068a2d8, prototype on, prototype off: standard output + standard error + exit code compared, 14 runs per unit: diagnostics, -fdump-ast,
written refs with and without keys, census, odr-uses, pp-record, declaration / expression / statement extents, deduction inputs, fn names,
IR at -O0, and -fdump-ast with the full option.
  all-headers unit, 6 configurations: 0 differences (84 runs per binary; 377 MB of written refs with keys alone).
  conformance corpus: 10554 files, 14 runs each, on = off = main in every run, except: 571 (file, run) pairs whose
text holds a random crash-file name (7 tests: 6 of the crash reporter, 1 marked as failing), the build's version or its resource directory.
  With those three replaced by a fixed word, all 571 are equal too. 5687 of the files compile; the rest are compared as error units.
  These runs used C++23 where a test names no standard; the runner's default is C++26. The 163 files that compile only as C++26 were run again
  as C++26: 0 differences.
In addition the head's check mode takes, before and after the computation, a hash of every variable's record (evaluation state included)
and the sizes of the declaration, expression, statement, type, constant, layout and subobject tables: equal in all 6 all-headers and 11305 other units.
A PCH and a module image written with the computation on and off are byte-identical (one small case each).
Not compared: the replay of module and PCH tests that need two compile steps (the corpus run compiles each file alone), and timing of diagnostics.

## Hard rule 2: PCH and modules
Restored PCH: the prefix's variables are ordinary variables of the restored AST, so they are counted; one case, equal to the same text without
the PCH. Imported module units: both bits true. This makes every importing unit read true.
Step 2 would need (reading): nothing in the PCH format if the consumer keeps recomputing the prefix; two bits and a count in the prefix's record if it
should not. For modules, the counts (instantiated not-empty, all actions, undecided) per unit in the image, i.e. an image version step, and a
rule for whether an importer counts a variable that the interface unit already emits.

## Rulings needed
1. The synthetic shapes over a stop value (four clearly, two by 0.1 to 0.2 % of instructions): accept, or bound them with a total-work cap per unit (the rest reads UNDECIDED)? I would add the
   per-variable step and memory caps and a total cap; on the 220 real units the summary evaluates 156 variables in all, so I expect no loss there (not measured).
2. The 4096-element list cap: keep? It costs one UNDECIDED variable per such list; no real unit measured has one.
3. A class-scope explicit specialization that instantiating the enclosing class re-makes: the prototype counts it as instantiated (the safe side).
4. Importing units: is "both bits true" acceptable to the client, or is the image step part of step 2?

## Not run, not proved
Wall time. aarch64. The refusal path of the interface. g++ 14 against the bits. A real unit with (a) true. The client's own units.

## Side finding
A list of 300000 elements `literal + enumerator` costs main 140 G instructions against 6.3 G for plain literals (`unsigned t[300000]={N+K,...}` with
`enum{K=3};`), with no option on. Nothing to do with this package; not investigated.
