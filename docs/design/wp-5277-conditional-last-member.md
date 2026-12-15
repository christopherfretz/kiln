# WP-5277: conditional macros at a member boundary

## Proposed R4 H3 exception

Certify a paste following a previous lexical sibling written entirely by one
conditionally defined object-like macro invocation. The invocation must end
exactly at the start of H3's gap, including when the gap is empty. For example:

```cpp
#ifdef ALT
#define DECL int y();
#else
#define DECL int z();
#endif
namespace ns { int x; DECL }
```

Placement should admit the byte after `DECL` and the byte at `}` in either
configuration. The invocation remains unstable. H3 can use this proof only
for the previous member and continues to check the other mentions in the
gap, including a conditional macro before a namespace head.

## Evidence

1. **Exhaustive definitions.** Require a closed, fully lexed `#if` chain with
   an explicit `#else` in the invocation's own file instance, preceding the
   invocation. Start with a chain and an invocation outside non-guard
   conditionals in that instance. If the instance has a strict whole-file
   guard, the chain and invocation share it. Match exactly one direct definition of
   the same macro in each arm, including skipped arms and every `#elif`.
   The arms consist of the definition and trivia. Match the arm set from
   the conditional structure against the individual definition sites.
   An absent definition, empty arm, nested conditional, unread text,
   malformed directive or missing/mismatched record fails the proof. Both a
   resolved and an unresolved include in an arm fail this check. A1's
   unreachable-arm reasoning and optional A5 give no credit here.
2. **Closed name and replacement lists.** Require that these are the name's
   only definition sites in the whole unit. Refuse open names, platform
   or prefix definitions, `#undef` (including skipped), macro-stack operation
   that may affect the name, or unread include that could conceal another
   definition or operation. Mixed or function-like definitions, `##`,
   builtins, pragmas and nested macro calls are outside this proof. Use the
   name table to reject a known replacement, open name or tainted name for
   each identifier in the body, including the type token. Disallow special
   preprocessing names. Apply the same closure checks to skipped definitions
   as to the live one.
3. **Complete declaration in every arm.** The initial recognizer accepts one
   unadorned builtin-type declaration `T id;` or parameterless function
   declaration `T id();` with an ordinary non-keyword identifier and a
   literal final semicolon. For example, allow `int`, `bool` and `double`,
   and allow `void` only with `()`. The lexer must see the entire supported
   replacement list, with no parameters, attributes or other tail tokens.
   This gives a complete declaration from a known declaration start.
   Braces or a last punctuation token alone are insufficient.
4. **Actual use.** Match the direct, raw object-like invocation to the entire
   observed previous-member span in the same instance, with no shared extent
   or enclosing macro argument. Prove the position immediately before the
   invocation is an ordinary admissible boundary in the same opening using
   the existing placement checks. Disable the new exception in this prefix
   check so its proof terminates and cannot depend on itself. All existing
   checks at the requested paste offset still apply. If the proof fails,
   preserve the existing H3 witness and refusal.

The prefix check supplies the declaration and scope context. The explicit
`#else` and one definition in each arm supply the exhaustive choice. Every
legal choice contributes one complete declaration with an unconsumed final
semicolon. The same raw token span is consumed regardless of the selected
arm. The isolated replacement lists cannot capture tokens across the paste
point, and the newline-delimited paste cannot change the invocation or its
replacement. This establishes a boundary in each well-formed configuration
covered by Placement's existing assumptions. Different declared names across
arms are permitted.

## Implementation boundary

Collect per-site proof data during the existing whole-unit definition scan.
`DefineSiteInfo` already carries instance, directive and arm path. Its
canonical replacement list is available at `record_user_define`.
`NameEntry::first_canon` is only the first definition and cannot stand in
for the other arms. Keep the proof separate from WP-5274's head-neutrality
and WP-5275's locally Fixed boundary effect. Head-neutrality allows trailing
attributes or declarator pieces, and a Fixed boundary effect does not prove
that the name is defined in every arm.

Resolve the arm coverage and close the name evidence when building the
cached configuration-scope index. Use the resulting candidate only in H3
at a matching previous sibling, with the scope and lexical checks using
that file instance. Apply the same rule for `placement_admissible` and
`placement_admissible_in` within their respective proof horizons. Leave H2's
conditional-directive boundaries and the classification of arbitrary
mentions unchanged. Record `R4-conditional-last-member` when H3 uses the
exception and retain the assumptions needed by the prefix check. The proof
uses existing PP and AST inputs and can be regenerated after restoration.

## Replay and tests

Baseline `728fcc4db` refuses both post-invocation offsets in the example
with `ConditionalArmChangesScope` at compat 19 and 22 under both
`-UALT` and `-DALT`. The same source with newline-delimited `int m;` pasted
there compiles with the baseline compiler and native Clang 19 and 22 under
both flags. An unconditional `DECL` is the existing admission control.

Use `int y(); [[nodiscard]]` in one arm and put `int following();` after
the invocation for the incomplete-declaration control. Both original arms
compile. Pasting `int m;` immediately after the macro redirects the
attribute to the variable and is rejected with `-Werror=ignored-attributes`
on both compilers at both compatibility levels. Pasting after the later
physical declaration remains admissible.

At both compatibility levels assert refusal for an undefined arm (including
a missing `#else`), a skipped opaque or unresolvable include, a skipped
`#undef`/redefinition, and an alternate body using token paste through a
helper. Also pin the boundaries of the exception: one incomplete
`#elif` among otherwise good arms, a macro supplying only the tail of a
sibling, a macro used as an ordinary unstable head prefix, and a macro
invocation nested in another expansion. Check both APIs, both active arms
where the source is valid, and the returned predecessor and proof tag on
admission. Use preprocessing structure evidence in the Placement tests and
compile the edited positive and attribute-negative twins independently.
