# WP-5106 amendment: rule S (selection facts read at completion and member use)


Text for the design doc and `spec/ast.md` §18.14.11:

> **Rule O, narrowed.** Only a use that caused an implicit instantiation fixes
> an answer. A class specialization instantiated before a partial
> specialization was declared keeps its certificate: a later partial
> specialization that would have matched it makes the program ill-formed, no
> diagnostic required. A name that was only formed, and a class whose member
> definitions are not instantiated yet, fix nothing: an explicit
> specialization of the class, or of one of its members, may still follow.
>
> **Rule S (selection facts).** Apart from its head bit (default arguments,
> read where a specialization name is formed), a class template has a
> *selection bit*, and each of its specializations a *selection mark*.
>
> - A declaration whose head part missed sets the selection bit of class
>   template T when it declares an explicit specialization of T; an explicit
>   specialization of a member (class, function, static data member,
>   enumeration or member template) of a specialization of T; or, outside its
>   class, a member of a specialization of T, whether explicit, partial or
>   implicit (which specialization receives the member was read from the
>   missed part). The same holds for each class template an enclosing class
>   is a specialization of.
> - A specialization whose pattern was chosen while the head bit of a partial
>   specialization of its template was set is marked.
> - A completion request for class C reads the selection bit of C's template
>   (and of the member template it was instantiated from), and the selection
>   bit and mark of every class enclosing C, whenever C's name was formed.
> - A use of a member of class C that requests no completion of C in the
>   reader reads the selection bit and mark of C and of every class enclosing
>   it: a member function, static data member, member template or member
>   alias template passed as a template argument, and a function reached
>   through the call closure of a constant evaluation.
> - A class specialization instantiated before a partial specialization was
>   declared carries no mark and is not charged by that partial (rule O).
>
> **Known limits.** An out-of-line member declaration whose qualifier is
> chosen by a missed read among classes that are not specializations of one
> class template (non-template classes named through an alias, or
> specializations of different templates) charges only the class that
> receives the member in this world.

Until rule S lands, the "Known limits" paragraph also lists the P and N
families: an explicit specialization of a class or of a member declared by a
missed head after the name was formed, and a member of a class specialization
used without a completion request, are not charged.

Implementation list for rule S (the prototype diff probe1589-full.diff shows each site; about 110 lines
plus image carriage):

1. `TemplState` (`templ/mod.rs`): a new set next to `body_miss`, keyed by
   first declaration (templates and marked specializations do not collide).
   Carry it in PCH snapshots and module images exactly like `body_miss`
   (`bmi_image/refs.rs`: field, collection, write, read, validation, restore,
   round-trip and bad-table tests).
2. Set sites (`written_keys.rs`): `insert_head_bits` for an explicit
   specialization or an explicitly specialized member (in addition to the
   head bit it sets today, which keeps every existing `.refs` row); a new
   walk for a declaration with `HAS_LEXICAL_CTX` over its enclosing classes
   (`spec_info` or `partial_spec_info` -> the primary's bit);
   `note_partial_head_bits` marks `spec` when it charges.
3. Read sites: `link_completion_as` (the existing deferred-qualifier, charge
   and excused branches apply unchanged); `probe_named_extent`; the callee
   check `body_missed`; the variable arm of the expression walk beside
   `var_partial_selection_charges`.
4. Tests: P, N and I rows above with both worlds, the clean twins k1, k1s,
   k2, ka4, ka4b, ka5, and O5b unchanged. Census: counts identical, only the
   `extent-charges` line moves.

