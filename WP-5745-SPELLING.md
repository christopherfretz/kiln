# WP-5745: spelling of the skipped state (proposal)

One "key" is one substitution of a template with fixed arguments. This page fixes what the dump and the API say when kiln skipped a part of it. Nothing here is built yet. In the examples the numbers and words come from the count probe (its provisional `unknown(...)` words are written `unknown`); the line form and the `text-only` values are what the new version should print.

## 1. Two sentences

- **`skipped=<n>`:** the number of written names and operators in the template that depend on its parameters and that kiln never looked up for this key, plus those for which kiln cannot tell. A written place counts once, however many pack elements it stands for. A skipped operand that has no such name of its own (`B<T>` in `A<T> || B<T>`) counts as 1, so `skipped=0` means that nothing was skipped.
- **`cert=1`:** kiln skipped nothing: it looked up every such name for these arguments, and the same holds for every key this one relies on. It does not say that every result has a row: a name that was looked up and left none is counted in `unrecorded`, which can be above 0 beside `cert=1`, as today.

`unrecorded=<n>` counts names that WERE looked up but left no row. It is never part of `skipped`, and it changes no certificate compared with today. A pack with no elements has nothing to look up, so it is not a skip.

## 2. Dump

The key's first line keeps its form. A key with something skipped now prints `cert=0` there, and its `unaccounted=` includes the skipped names. The details stand on lines of their own:

```
keys  key=<text> rows=<r> unaccounted=<k> [...] cert=<0|1>
keys  key=<text> skipped=<n|?> unrecorded=<m|?> text-only=<0|1> through=<0|1>
keys  key=<text> skipped-reason=<word>:<n>
keys  key=<text> skipped-at=<file:line:col> reason=<word>
```

- The second line is printed for a key with `skipped` or `unrecorded` above 0, and for a key that relies on such a skip.
- `text-only=1` is the new state, "certified by the text only": skips are the only thing that keeps `cert` at 0, here and in every key it relies on.
- `through=1`: a key it relies on has skipped names.
- One `skipped-reason=` line per word; the numbers add up to `skipped`. `?` means that kiln cannot count them; treat it as more than 0.
- `not-reached=after-failure` lines stay as they are. Those names are also counted in `skipped`.

## 3. The words

"Trigger" follows the ruling: only the words shown never to be evaluated by any compiler are no trigger.

| Word | Meaning | Trigger |
|---|---|---|
| `pack-element-after-failed` | later element of a pack expansion in a template argument or parameter list | no |
| `conjunct-after-unsatisfied` | right side of `&&` in a constraint, skipped as a whole | no |
| `disjunct-after-satisfied` | right side of `\|\|` in a constraint, skipped as a whole | no |
| `discarded-statement` | branch dropped by `if constexpr` whose condition no longer depends on a parameter | no |
| `concept-argument-of-skipped` | family 1: an argument of a concept-id that only the skipped part uses | yes |
| `fold-element-after-deciding` | family 2: a fold element after the one that decided | yes |
| `atom-operand-after-deciding` | family 3: right side of `&&`, `\|\|` or `?:` inside one atomic constraint | yes |
| `discarded-in-dependent-lambda` | family 5: dropped branch in a generic lambda whose condition still depends on a parameter | yes |
| `rest-of-expression` | same expression, after the failed part | yes |
| `later-requirement` | later requirement of the same requires-expression | yes |
| `rest-of-trial` | rest of a candidate's trial | yes |
| `rest-of-deduction` | rest of a deduction | yes |
| `rest-of-declaration` | later parameters and default template arguments | yes |
| `unknown` | everything kiln cannot classify | yes |

**What the probe can tell today:** the first three words and the fold word. All others print `unknown`. The five `rest-of-...` and `later-requirement` words, and families 1 and 3, need extra work in the skipping places. Since they are triggers like `unknown`, I propose to reserve the words and to print `unknown` in the first version. Tell us if you need any of them apart.

**The two `discarded` words are reserved too:** kiln writes no key for the body of an instantiated function, so there is no key line to put them on.

**Family 4** (parts that depend on no parameter) needs no word. Those names are recorded as rows when the template is defined.

### Examples

```cpp
template <class... B> auto f(int) -> first<char, ei<B::value>...>;   // f<Y, N, Y>(0), N::value is false
keys  key=deduce:f... skipped=1 unrecorded=0 text-only=1 through=0
keys  key=deduce:f... skipped-reason=pack-element-after-failed:1

template <class T> concept C = N<T> && requires(T t) { look(t); };   // N<int> is false
keys  key=sat:C@2:28<int> skipped=1 unrecorded=0 text-only=1 through=0
keys  key=sat:C@2:28<int> skipped-reason=conjunct-after-unsatisfied:1

template <class T> concept C = Y<T> || (B<T> && N<T>);               // Y<int> is true
keys  key=sat:C@2:28<int> skipped=2 unrecorded=0 text-only=1 through=0
keys  key=sat:C@2:28<int> skipped-reason=disjunct-after-satisfied:2

template <class... B> auto f(int) -> decltype((... + mk(B{})));      // the second + fails
keys  key=deduce:f... skipped=1 unrecorded=0 text-only=1 through=0
keys  key=deduce:f... skipped-reason=fold-element-after-deciding:1

template <class T> concept C = No<T> && D<T, typename K<T>::type>;   // No<int> is false; the skipped part alone uses K<T>::type
keys  key=sat:C@2:94<int> skipped=1 unrecorded=0 text-only=1 through=0
keys  key=sat:C@2:94<int> skipped-reason=unknown:1                   // later: concept-argument-of-skipped
```

## 4. API (`WrittenRefs`)

```rust
#[non_exhaustive] #[repr(u8)]
pub enum SkipReason { Unknown, PackElement, Conjunct, Disjunct, DiscardedStatement, ConceptArgument,
    FoldElement, AtomOperand, DiscardedInLambda, RestOfExpression, LaterRequirement, RestOfTrial,
    RestOfDeduction, RestOfDeclaration }                       // spelling() gives the word

pub struct KeySkips<'a> {
    pub skipped: Option<u32>,                                  // None = cannot be counted, treat as > 0
    pub unrecorded: Option<u32>,
    pub reasons: &'a [(SkipReason, u32)],                      // adds up to `skipped`
}
pub struct KeyEntities {
    pub pattern: DeclId, pub arguments: Vec<DeclId>,           // arguments: every entity in them, recursively
    pub files: Vec<FileId>,                                    // of the pattern and of all arguments
    pub namespaces: Vec<DeclId>,                               // associated namespaces, as kiln's ADL finds them
    pub complete: bool,                                        // false: something is missing, treat as live
}
pub fn subst_skips(&self, id: SubstKeyId) -> Option<KeySkips<'_>>;          // None = nothing skipped, nothing unrecorded
pub fn subst_text_only(&self, ast: &Ast) -> Vec<bool>;                      // by key, like subst_certified
pub fn subst_key_entities(&self, id: SubstKeyId, ast: &Ast) -> KeyEntities; // computed on request
```

Type names may still change in small ways. The key's place in the unit is `SubstKeyId::index()`. In the dump the entities appear only with a further option (`-fkiln-dump-key-entities`), one line per key, as the probe prints them today.

## 5. What an older reader sees

| Reader | A key with something skipped | Result |
|---|---|---|
| dump, looks for `cert=1` | `cert=0` | not certified |
| dump, reads `unaccounted=` | a number above 0; a key that only relies on it still has 0, as for any uncertified key today | not certified, if the reader follows the keys it relies on |
| dump, does not know the new lines | ignores or rejects them | no wrong certificate |
| API, `subst_certified()` | `false`, also for every key that relies on it | not certified |
| API, `SubstKey::unaccounted()` | above 0; the same remark | not certified, with the same condition |
| PCH or module file from an older kiln | refused by its format number | no old answer is read |

Cost for an older reader: it loses certificates it has today. In the probe's count of 82 libstdc++ 14 headers, each its own unit at C++17 and level 19, that is 207 of 15,449 `cert=1` keys that skip something themselves, and further keys that rely on them.

## 6. Limits

- Withheld keys (a run that wrote no key) are not covered: WP-5753.
- Dropped statements in function bodies have no key and therefore no line.

## 7. Questions to answer

1. Are the lines, the field names and the words right as they stand?
2. May the trigger words that kiln cannot tell apart yet all print `unknown` in the first version?
3. Is `cert=0` plus `text-only=1` right for the new state? A third value such as `cert=text` is not proposed: a reader that only tests for `cert=0` would take it as certified.
