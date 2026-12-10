# WP-5033: builtin type traits accounted through the extents they read
Base ff5cb74a (WP-5026). Only `is_pure_type_trait` is proved (written_keys.rs:4731); other `TypeTraitExpr`s charge (a), e.g.
`alias:Ctor<Plain, int>`, `base-clause:CtorBase<CleanBox<int>>` read `unaccounted=1`. No trait answer is cached: `build_type_trait`
(traits.rs:139) evaluates at every non-dependent node build; what it instantiates raises WP-5026 events to that moment's holder.
## 1. Families
 T1 class property (`table::completeness` Element/BoundedElement/Class/NonUnionClass; `IsBaseOf`, `IsVirtualBaseOf`): read operand
   completions (bits, bases, fields, layout); `HasTrivial*`, `HasVirtualDestructor`, `CanPassInRegs`, `Is*Destructible`,
   `IsTriviallyEqualityComparable` also select special members or `==`.
 T2 operation (`Is{,Nothrow,Trivially}Constructible`, `Is*Assignable`, `Is{,Nothrow}Convertible{,To}`, `Is*Invocable`,
   `Reference*FromTemporary`, `HasNothrow*`, spaceship): overload resolution, access, deletedness; may form ctor/conversion template
   specializations, declare implicit members, instantiate default args/member initializers, deduce returns, check constraints.
 T3 charged as today: `IsCompleteType` (order-dependent), `StructuredBindingSize` (reads `tuple_size`), `IsLayoutCompatible`,
   `IsPointerInterconvertibleBaseOf`, `IsStructural` (completeness None), unlisted traits, `ArrayTypeTraitExpr`, `ExpressionTraitExpr`.
## 2. Mechanism
 M1 proof by holder: `build_type_trait` maps a non-dependent T1/T2 node to its evaluation holder (transient `trait_holders`,
   recording holders only: Key(index, serial), Extent(depth, entity), Attempt(depth)). The node is proved iff the stamp equals the
   current holder, which already got every event (X1). Same for the VarInit/ConstexprBody closing proof (`is_pure_builtin_type_trait`).
   Cleared when no holder is open; no holder spans a PCH prefix or BMI, so no format bump.
 M2 delegation: each T1/T2 operand class (refs, cv, arrays peeled) passes once through `link_completion`: completion link (D2), X3 if
   `extent_miss` holds it. `trait_complete` already does this for most; `__is_base_of(X, X)` and reference operands are added.
 M3 lazy member extents: `begin_extent(member)`/`end_extent` around member facts computed lazily outside the class extent:
   `declare_implicit`, implicit/defaulted exception specs (`implicit_nothrow`), inheriting ctors, defaulted `==`/`<=>` deletedness.
   A miss enters `extent_miss` and charges the holder below. Reuse: `add_candidate` (overload/best.rs:59) and `select_special`
   results probe `extent_miss`. H4's ExceptionSpec proof then accepts a computed member spec that did not miss.
 M4 operation walk over T2's built `e` (in its SFINAE frame; unevaluated operands skipped): default arg / member init → `reach_part`;
   each named function → M3 probe, plus, for Nothrow, observed `reach_part(ExceptionSpec)` (what `can_throw` reads). M1 stamps after M4.
## 3. Reuse = first use
Each build re-runs the evaluation; each cached sub-result it reads charges reuse as first use: class completion (H3/`end_extent`),
function specialization (`deduced_signature_missed`), lazy member (M3), exception spec (H4+M4), default arg and member initializer
(backstop+M4), deduced return (`try_deduce_return_type`), satisfaction (D1). A reused node (alias cache, a completed class's base
clause, variable specialization) is never re-proved: its key or entity carries it (D1/D2). Charges saturate per key. Gates: shadow
repeat (`KILN_VERIFY_WRITTEN_REFS`), reuse-vs-first-use tests.
## 4. Fail-open risks, cost, what stays charged
R1 evaluated under another holder (non-dependent pattern node; Repeat/Blocked/None; suspended trial): no stamp, charges. R2 lazy members
cached without extent: M3. R3 `resolve_exc(observed=false)` skips implicit ctors/dtors that `can_throw` reads: M4. R4 backstop charges a
default arg or member initializer only at first instantiation: M4. R5 a false answer has no expression: failed deduction re-substitutes
and charges; deleted or inaccessible candidates hit the M3 probe. R6 incomplete-specialization reads: T3. R7 `KeyedBase<int>`'s charged
BaseClause key: reader complete by D2. Cost: a map insert/lookup per non-dependent T1/T2 build/walk; a probe per candidate while
`extent_miss` is non-empty; a push/pop per lazy member; M4 a few nodes per T2 evaluation, O(1) off-holder skip. Still charged:
T3, R1, every M2-M4 charge, `quiet_trait` (no `TypeTraitExpr`).
