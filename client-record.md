# The record a tooling client asks of the emitted-definitions query (WP-5890)

Relayed from a tooling client's design for its own side of the query. The programs in `programs/` are the client's;
each was compiled by it with the compilers named in the table below. "7 / 50" are the exit values of two images of one
build (before and after a move of code); a bold second value means the two images differ in what runs.

## What changes against the first agreement

1. NO tree-level "used in this unit" fact is needed in step 1. The set of emitted symbols follows from roots, presence
   and equal bodies.
2. The filter: declarations without a body are dropped (and counted) EXCEPT (a) those the unit odr-uses and does not
   define (the object's undefined references) and (b) those that carry the bit below. An unevaluated use must not make
   such an entry. `f10b.cpp` is the program that passes without (a).
3. The bit has three places: `written`, `templated_body` (a pattern), `instantiation`. A declaration with the bit is
   listed even when it was joined to nothing. The first count wanted is the number of `instantiation` ones on real code
   (expected 0). `b2.cpp` shows why an instantiation's redeclaration is treated apart: both images hold the same
   declarations and only the moment of instantiation moves.
4. Every field is a closed enumeration (the client matches without a default arm). Entries are paired by the client's
   own key of `decl`, never by a redeclaration chain or a symbol string.
5. Later: `unknown(compilers_differ)` for a `used` static data member of a class template whose class alone is
   instantiated (`used.cpp`: g++ 13 / 14 define it, clang 19 does not).
6. A question to answer: can the record give `start_up` (the static-initialization fact) for every variable entry
   WITHOUT the write of the variable's evaluated value that turning the static-initialization facts on causes today?

Step 1 for the client = entries, `class`, `name`, the bit, `identity`. `attrs`, `start_up`, `holder` can follow.
The order of two members of one named section (`order.cpp`) is NOT part of this record.

## The record

Asked of kiln (WP-5890), one call per finished unit, at the observer's clang
level. **Every field is a closed enum; the client matches without a default arm.**

| field | content |
|---|---|
| `decl` | the declaration the entry is about (for a definition, the defining one) |
| `holder` | for a local definition (static local, member of a local class, closure member): the nearest enclosing declaration that is not local; else none |
| `what` | function, variable, vtable group |
| `class` | `always(why)`, `on_use(why)`, `elsewhere(why)`, `no_symbol(why)`, `unknown(why)`: today's `Emission`, extended to variables |
| `name` | `mangled` (a function of the entity; no bytes) or `literal(bytes, why)`: C language linkage, asm label, other |
| `attrs` | the attributes the definition has for emission, as kiln applies them: `section`, `weak`, `used`, `retain`, visibility, `gnu_inline`, `selectany`, `init_priority`, `constructor`/`destructor` with priority, `internal_linkage`, TLS model; kind and argument bytes |
| `start_up` | variables: the static-initialization fact (`spec/ast.md` §25: init none/constant/early/dynamic/not evaluated, destruction trivial/constant/registered) |
| `foreign` | the bit agreed with kiln: each attributed block-scope or friend redeclaration of the entity: attribute kinds, and `written` / `templated_body` (a pattern) / `instantiation` |
| `identity` | `usable`, or `none(why)` |

Entries listed: every definition (locals too); every declaration without a
definition that the unit **odr-uses** (the object's undefined references);
every declaration with a non-empty `foreign`, also when kiln joined it to
nothing. Declarations without a body that are neither are filtered, counted.
File-scope `asm` is not an emission row: it is a declared content-keyed unit
already, compared on both sides; kiln's own entry for
it is ignored here and that is stated.

Two requests beyond what kiln listed:
- The **odr-used, undefined** entries. Without them `f10b` passes: a strong,
  unattributed block-scope declaration in a templated body, a friend that one
  image alone defines, a definition in another file: 7 then 50 at `-O2` with
  g++ 13 and clang 19 **[compiled]**. No attribute, so no bit.
- `unknown(compilers_differ)` for a declaration an instantiation made that is
  `used` and whose pattern is defined, where the modelled compiler does not
## Programs the client compiled (directory `programs/`)

| program | shape | g++ 13 | g++ 14 | clang 19 |
|---|---|---|---|---|
| `f11v`, `f11f`, `f11s` | label (variable, function), `section` (function) on a block declaration in a template that one image instantiates early; definition follows | 7 / 7 | 7 / 7 | 7 / **50** |
| same, instantiation deferred to the end of the unit | | 7 / 7 | 7 / 7 | 7 / 7 |
| `b2` | both images instantiate; only the moment moves | 7 / 7 | 7 / 7 | 7 / **50** |
| `f10` | friend defined by one image, named by a `weak` block declaration in a template | no link / 50 | no link / 50 | 7 / **50** |
| `f10b` (`-O2`) | the same, strong, defined in another file too | 7 / **50** | not run | 7 / **50** |
| `fr_w` | `weak` on a friend of an instantiated class, definition later | `T` / **`W`** | `T` / **`W`** | `T` / `T` |
| `fr_s`, `fr_l` | `section`, label on such a friend | 7/7, 7/7 | 7/**50**, 7/7 | 7/7, 7/**50** |
| `nt_s` | `section` on a plain block declaration | 7 | 7 | 50 |
| `dyn` | instantiated static member with a dynamic initialiser, asked for in an unevaluated operand | 7 / **50** | 7 / **50** | 7 / **50** |
| `used` | `used` function / static data member of a class template, class alone instantiated | both defined | both defined | function only |
| `unreach`, `intinst` | instantiation that nothing emitted reaches | external: none; internal: emitted at `-O0` | same | none |
| `order` | two members of one section, requested in swapped order | no link | 7 / **50** | 7 / **50** |

