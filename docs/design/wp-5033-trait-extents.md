# WP-5033: builtin type traits accounted through the extents they read (before: only `is_pure_type_trait` proved; no answer cached)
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
 M2 read set (WP-5055): a scope around the evaluation in `eval_type_trait` records each class it reads: operands (G0); both
   types of a conversion at `build_conversion_set` (the one place user-defined conversions are enumerated) or with a braced-list
   argument, and the object type (G1); each candidate's class and lexical class (G2, at `add_candidate`,
   `add_conversion_candidate` and `Sema::new_candidate`, the only way to make a candidate); ADL's associated
   classes (G3); every requested completion (G4, `link_completion`), base query (G5, `complete_class` / `defined_class`; `derived_from_at` reads its base class only when that is
   invalid or not complete, the derived class's walk covering a base among its bases),
   special member or definition-bit read (G6, `class_def`, `select_special`), aggregate class (G7), every class scope
   `enter_inst_context` enters (G8: constraint checks and member instantiations, enclosing classes included), the PR99599
   converting-constructor test (G9) and the class of each temporary or deleted object whose destructor the nothrow walks
   (`trait_operation_walk`, `can_throw`, `delete_can_throw`) look up (G10). Refs, cv and arrays are peeled; a pointer, member
   pointer or function type names no read (its classes are read by G4, G5 or a formed call); template
   arguments are not entered. At the end each read class with a definition is linked (`link_completion`: X3 on its own bit, R3
   partial-match keys) and walked: it charges if `extent_miss` holds it or any subobject class (bases, fields, arrays peeled;
   every class incl. implicit instantiations), past height 16, or at an unwalkable one (incl. a definition being completed
   with no open extent of its own; a class under its own open extent reads as missed iff that extent already missed, or,
   under a re-opened class extent, iff the class is already in `extent_miss`). Walks
   memoized per class (pure in subobjects + `extent_miss`; none under an open extent; a memoized clean class entering
   `extent_miss` drops all clean answers). A class no extent of its own covers is accounted like a specialization with no
   arguments: a declaration extent from its head (before the base clause) through its completion at `}`, re-opened for its
   late default arguments, exception specifications and default member initializers, not its bodies (except the body of a
   member with a placeholder return type, whose deduction decides its type: WP-5055 r3); a class with no parsed
   head opens it at `}`; misses → `extent_miss`, observed (a nested class charges its enclosing one). A member alias
   template's key links its class (X3) when it opens, for a class with a declaration extent (not an instantiation). Debug builds under verification audit each evaluation: a class definition
   looked up outside the read set's subobject closure, the classes being defined and the extents it opened charges (identity
   and bookkeeping lookups run under `audit_quiet`).
 M3 lazy member extents: `begin_member_extent`/`end_member_extent` around member facts computed lazily outside the class extent:
   `declare_implicit`, inheriting ctors, out-of-line defaulted `==`/`<=>` deletedness (Declaration: `extent_miss`), implicit/defaulted
   exception specs (`implicit_nothrow`, `resolve_cmp_exc`; ExceptionSpec: new `exc_spec_miss`, carried in PCH (307) and BMI (195)).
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
BaseClause key: reader complete by D2. R8 members unrelated code declared: no blanket probe (M2/M3). Cost: M1 a map op per node;
M2 a push per gate in a scope, one walk per class per unit (memo); a probe per candidate; a push/pop per lazy member; M4 <= 4096 nodes. Still charged: T3, R1,
M2-M4 charges, `quiet_trait`.
