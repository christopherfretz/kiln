# WP-5033: builtin type traits accounted through the extents they read
Base ff5cb74a: only `is_pure_type_trait` was proved. No trait answer is cached: `build_type_trait` re-evaluates at each build.
## 1. Families
 T1 class property (`table::completeness` Element/BoundedElement/Class/NonUnionClass; `IsBaseOf`, `IsVirtualBaseOf`): read operand
   completions (bits, bases, fields, layout); `HasTrivial*`, `HasVirtualDestructor`, `CanPassInRegs`, `Is*Destructible`,
   `IsTriviallyEqualityComparable` also select special members or `==`.
 T2 operation (`Is{,Nothrow,Trivially}Constructible`, `Is*Assignable`, `Is{,Nothrow}Convertible{,To}`, `Is*Invocable`,
   `Reference*FromTemporary`, `HasNothrow*`, spaceship): overload resolution, access, deletedness; may form ctor/conversion template
   specializations, declare implicit members, instantiate default args/member initializers, deduce returns, check constraints.
 T3 charged: `IsCompleteType` (order-dependent), `StructuredBindingSize` (`tuple_size`), `IsLayoutCompatible`, `IsStructural`,
   `IsPointerInterconvertibleBaseOf` (completeness None), unlisted traits, `ArrayTypeTraitExpr`, `ExpressionTraitExpr`.
## 2. Mechanism
 M1 proof by holder: `build_type_trait` stamps a non-dependent T1/T2 node with its evaluation holder (transient `trait_holders`,
   recording holders only: Key(index, serial), Extent(serial), Attempt(serial, in_default); serials never repeat). The node is proved
   iff the stamp equals the current holder, which already got every event (X1). The VarInit/ConstexprBody closing proof accepts a
   T1/T2 node stamped Key(that scope). Cleared when no holder is open; never spans a PCH prefix or BMI.
 M2 operand probe: each T1/T2 operand class (refs, cv, arrays peeled) charges if `extent_miss` holds it or, transitively, a subobject
   class's (bases, fields, arrays peeled; every class, implicit instantiations included: r3), past height 16, or at an unwalkable one.
   Memoized per class (`KeyScopes::operand_walks`): a pure function of subobjects + `extent_miss`; no memo under an open extent; a
   memoized clean class entering `extent_miss` drops all clean answers. A class no instantiation extent covers completes in a
   completion extent (misses → `extent_miss`).
 M3 lazy member extents: `begin_member_extent`/`end_member_extent` around member facts computed lazily outside the class extent:
   `declare_implicit`, inheriting ctors, out-of-line defaulted `==`/`<=>` deletedness (Declaration: `extent_miss`), implicit/defaulted
   exception specs (`implicit_nothrow`, `resolve_cmp_exc`; ExceptionSpec: new `exc_spec_miss`, carried in PCH (302) and BMI (194)).
   A miss charges the holder below. Reuse: `add_candidate`, dtor `select_special`, inheriting-ctor cache hits, `__is_trivial`'s
   trivial default ctor probe `extent_miss`; H4 accepts a computed member spec not in `exc_spec_miss`. Order-independent: a T1 trait
   reads a lazy member only where it declares it if absent; `__builtin_is_implicit_lifetime`'s trivial default ctor read charges.
 M4 operation walk over T2's built `e` (in its SFINAE frame; unevaluated operands skipped): default arg / member init → `reach_part`;
   each named function → M3 probe, plus, for Nothrow, observed `reach_part(ExceptionSpec)` (what `can_throw` reads). M1 stamps after M4.
## 3. Reuse = first use
Each build re-runs the evaluation; each cached sub-result it reads charges reuse as first use: class completion (H3/`end_extent`),
function specialization (`deduced_signature_missed`), lazy member (M3), exception spec (H4+M4), default arg and member initializer
(backstop+M4), deduced return (`try_deduce_return_type`), satisfaction (D1). A reused node (alias cache, a completed class's base
clause, variable specialization) is never re-proved: its key or entity carries it (D1/D2). Charges saturate per key.
## 4. Fail-open risks, cost, what stays charged
R1 evaluated under another holder (non-dependent pattern node; Repeat/Blocked/None; suspended trial): no stamp, charges. R2 lazy members
cached without extent: M3. R3 `resolve_exc(observed=false)` skips implicit ctors/dtors that `can_throw` reads: M4. R4 backstop charges a
default arg or member initializer only at first instantiation: M4. R5 a false answer has no expression: failed deduction re-substitutes
and charges; deleted or inaccessible candidates hit the M3 probe. R6 incomplete-specialization reads: T3. R7 `KeyedBase<int>`'s charged
BaseClause key: reader complete by D2. R8 members unrelated code declared: no blanket probe (M2/M3). Cost: a map insert/lookup per
non-dependent T1/T2 build/walk; a probe per candidate while `extent_miss` is non-empty; a push/pop per lazy member; M4 a few nodes per
T2 evaluation (fail-closed past 4096). Still charged: T3, R1, every M2-M4 charge, `quiet_trait`.
