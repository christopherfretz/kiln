# WP-5736, step 1: a mark for entries that a failed requirement leaves without a row

Report only. No product code was written for the package. Everything was measured on main at 301d44dbb on x86_64.

How to read it:

- Each sentence about a fact is labelled **(run)**, a program or a dump showed it, or **(read)**, I read it in the source, the specification or the C++ draft and did not test it. Tables of exit values are all (run).
- "7/50" means: exit value 7 before and 50 after the type moved from namespace `legacy` to namespace `acme`. A changed value means the compiler evaluated the observed entry. "7/7" means it did not. "Key" is a written-reference key. "Charged" means the entry counts in `unaccounted`.
- Draft paragraphs are from the current public working draft. I did not compare them with the published C++20 text.
  - **G5** is [expr.prim.req.general]/5: "The substitution and semantic constraint checking proceeds in lexical order and stops when a condition that determines the result of the requires-expression is encountered."
  - **D7** is [temp.deduct.general]/7: "The substitution proceeds in lexical order and stops when a condition that causes deduction to fail is encountered."
  - **D8** is [temp.deduct.general]/8.

## 1. The answer

1. **`operand-failed` is not workable. I recommend dropping it.** It fails for calls, for `new`, for member names and also for plain binary operators, and it fails under clang as well as under g++ (O1 to O11). In the measured headers it gives **0** keys that could be certified safely.
2. **`after-stop` is workable as a statement about kiln, but not as a promise about every compiler.** It gives everything the headers gain and it covers the requested one-line form. Restricted to one level of template parameters it survived all attacks but three. In S5 and S7 g++ accepts the requirement that kiln fails. In S6 all five compilers accept it, and kiln is wrong there.
3. **Gain in counts:** between 0 and 22 keys per translation unit go to `unaccounted=0 cert=1`. All five `<string>` keys at level 19 are among them.
4. **Cost:** one row per marked entry. That is at most 55 rows, about 1.8 KB of table and about 10 KB of dump text in the largest unit. A PCH step and an image step are needed. Time is not measured, because that needs code.
5. **The mark that main already has, `not-reached=after-failure`, has the same weakness, and not only under g++.** F1 gives 7/50 in all five compilers; kiln gives 7/7 and certifies the key. By the text kiln's 7/7 is right.
6. **Side finding, a kiln defect:** `new int[N]` with a negative constant `N` that depends on a template parameter. The text makes it valid in an unevaluated operand, five compilers accept it, and kiln rejects it. kiln then silently chooses another overload (section 3.3).

By the text kiln should not change its evaluation for any pair except S6. For six pairs the text leaves it open: S3, S4, O3, O4, O10, O11.

## 2. Decisions needed

1. **What does `cert=1` promise?** Either (A) "kiln evaluated nothing else, and by the text nothing else is evaluated", or (B) "no compiler we know evaluates anything else". Under (A) `after-stop` can be built and `after-failure` can stay. Under (B) neither may certify. **I recommend (A) together with a visible count of marked entries on the key's summary line**, so that a tool which needs (B) can refuse such keys itself.
2. **Drop `operand-failed`?** I recommend yes.
3. **Restrict `after-stop` to one level of template parameters?** I recommend yes. It costs nothing in the measured headers: every key that gains is of that kind (run). The restricted rule is **tested, not ruled**.
4. **WP-5745: should `after-failure` stop certifying?** The price is in section 11. Under (A) it can stay, but failed deduction keys need the same visible count; today they show nothing.
5. **File the `new int[N]` defect** as a package of its own?
6. **Order.** The change meets WP-5613 and WP-5603 in the same functions (section 12). I recommend building on both.

## 3. All pairs in one table

Flags: `-std=c++20 -w`; for kiln also `--target=x86_64-unknown-linux-gnu -fclang-compat=22` or `19`. The complete programs are in appendix A. kiln's records for the two halves of a pair are equal for A, N, S, O and F, apart from the namespace name and source positions (run).

"The mark fails under" lists the compilers for which a marked entry decides the result. The last column gives the verdict by the text. All verdicts are (read).

### 3.1 The two proposed marks, then the mark on main

| pair | what it is | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | kiln 22 | kiln 19 | the mark fails under | what the text asks for |
|---|---|---|---|---|---|---|---|---|---|---|
| S1 | after-stop, friend function template | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: [temp.inst]: a requires-clause is not instantiated with the class; at the check G5 stops at `U::nope` |
| S2 | after-stop, member template with a base and a using-declaration | 7/50 | 7/50 | 7/7 | 7/7 | 7/50 | 7/7 | 7/7 | clang 22, clang 19, g++ 16.1 | kiln right: as S1 |
| S3 | after-stop, generic lambda in a concept | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | open: `T` is known before `U`; I found no sentence on how much of the inner body is substituted when the outer argument arrives |
| S4 | after-stop, member alias template | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | open: as S3, for the declaration of a member alias template |
| S5 | after-stop, one level, first requirement accepted by g++ | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: `alignof` needs a complete object type ([expr.alignof]/1); a function type is not one, so the requirement fails |
| S6 | after-stop, one level, first requirement rejected by kiln only | 7/50 | 7/50 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | clang 22, clang 19, g++ 13, g++ 14, g++ 16.1 | **kiln wrong**: see section 3.3 |
| S7 | after-stop, one level, a return type that g++ accepts | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: the substitution into the return-type-requirement fails ([expr.prim.req.compound]/1), so the value is false |

| pair | what it is | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | kiln 22 | kiln 19 | the mark fails under | what the text asks for |
|---|---|---|---|---|---|---|---|---|---|---|
| O1 | operand-failed, call operator | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right, by my reading: the call is formed after its operands; the text does not say when `Box<T>` must be complete |
| O2 | operand-failed, unqualified callee name | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right, by my reading: the argument-dependent lookup needs all argument types |
| O3 | operand-failed, new with a braced initializer | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | open: `Box<T>` stands before `T::nope`; the text does not say when it must be complete |
| O4 | operand-failed, new with an array bound | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | open: as O3 |
| O5 | operand-failed, binary operator, deleted function | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | kiln right: the call of a deleted function is ill-formed ([dcl.fct.def.delete]/2) and ends before `+` is formed |
| O6 | operand-failed, binary operator, private constructor | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | kiln right: access is part of the substitution (D8, note); both operands come before `==` is formed |
| O7 | operand-failed, binary operator, void pointer | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | kiln right: `*` needs a pointer to an object or function type ([expr.unary.op]/1) |
| O8 | operand-failed, binary operator, array of size zero | 7/7 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 19 | kiln right: an array bound must be greater than zero ([dcl.array]) |
| O9 | operand-failed, binary operator, alignof of a function type | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: as S5 |
| O10 | member name after a failed qualifier | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | open, leans to kiln wrong: the lookup context of `T` after `b.` is the class of `b` ([basic.lookup.qual.general]/2), so the class is needed before `T::nope` |
| O11 | template name with a failed argument | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | clang 22, clang 19 | open, leans to kiln wrong: `f` is looked up in the class of `b` and stands before `T::nope` |

Controls, entries that stay charged under both clauses:

| pair | what it is | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | kiln 22 | kiln 19 | the mark fails under | what the text asks for |
|---|---|---|---|---|---|---|---|---|---|---|
| A1 | `T::nope + hit(t)`, the brief's `rest-gcc` | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | (not marked) | kiln right: G5: `T::nope` comes first and decides |
| A2 | `{ T::nope } -> Is<decltype(hit(t))>`, the brief's `rest-clang` | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | (not marked) | kiln right: G5: the expression comes before the return type |
| N1 | control: noexcept fails, then a return type | 7/50 | 7/50 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | (not marked) | kiln right: G5: the `noexcept` condition is not met before the return type is reached; the numbered steps of [expr.prim.req.compound]/1 have the same order |
| N2 | control: plain atom | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | (not marked) | kiln right: an atom is substituted like a deduction, [temp.constr.atomic]/3 with D7 |

The mark `not-reached=after-failure` that main already has (section 10):

| pair | what it is | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 | kiln 22 | kiln 19 | the mark fails under | what the text asks for |
|---|---|---|---|---|---|---|---|---|---|---|
| F1 | `decltype(del(t) + hit(t))`, `del` deleted | 7/50 | 7/50 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | clang 22, clang 19, g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `del(t)` is ill-formed and stands before `hit(t)` |
| F2 | `decltype(alignof(function type) + hit(t))` | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7, with the reason of S5 |
| k1 | `decltype(T::nope + hit(t))` as return type | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| k2 | same, in the argument of a partial specialization | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| k3 | same, in an alias template | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| k4 | same, in a default template argument | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| k5 | same, in an array bound of a parameter | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| k6 | `decltype(T::nope, 0, hit(t))` | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| k7 | `T::nope` and `hit` in two default arguments | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | none | kiln right: D7; all compilers agree |
| k8 | `T::nope` and `hit` in two arguments of `void_t` | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | none | kiln right: D7; all compilers agree |
| k9 | the two in two arguments of a class template | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | none | kiln right: D7; all compilers agree |
| k10 | the two in two parameters | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | none | kiln right: D7; all compilers agree |
| h3 | `sizeof(int[0]) + hit(t)` | 7/7 | 7/50 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | clang 19, g++ 13, g++ 14, g++ 16.1 | kiln right: D7, with the reason of O8 |
| h4 | `(Priv<T>(1, 2), hit(t))`, private constructor | 7/50 | 7/50 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | clang 22, clang 19, g++ 13, g++ 14, g++ 16.1 | kiln right: D7, with the reason of O6 |
| h5 | `T::nope + hard(t)`, `hard` has an error in its body | 7/7 | 7/7 | rejected/rejected | rejected/rejected | rejected/rejected | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 (see the notes) | kiln right: D7: `T::nope` stands first |
| h6 | `T::nope + Rec<0, T>::v`, endless recursion | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | none | kiln right: D7; all compilers agree |
| h7 | `hit(T::nope, t)` | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | 7/7 | none | kiln right: D7; all compilers agree |
| h8 | `T::nope + sizeof(K<T>)` | 7/7 | 7/7 | 50/50 | 50/50 | 50/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 (see the notes) | kiln right: D7: `T::nope` stands first |
| h9 | `T::nope + sizeof(hit(t))` | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| h10 | `T::nope ? hit(t) : 0` | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |
| h11 | `(T::nope && hit(t))` | 7/7 | 7/7 | 7/50 | 7/50 | 7/50 | 7/7 | 7/7 | g++ 13, g++ 14, g++ 16.1 | kiln right: D7: `T::nope` stands first |

Notes to the tables:

- **S3 and S4 could not have been certified anyway.** (run) Their keys count one miss besides `hit`, so they stay at `cert=0`. In all other S and O pairs, and in F1 and F2, the marked entry is the only thing between the key and `cert=1`, or the key is certified today.
- **S1 and S2 are the reason for the one-level restriction**; S5 to S7 are what remains with it.
- **h5:** g++ rejects the program, because it instantiates the body of `hard`.
- **h8:** g++ completes `K<E>` in both halves, so the value is 50 twice. The mark is wrong there although the pair does not change.
- **h4 and h7 are not certified on main.** (run) For h4 kiln commits no key, for h7 the key has one charged entry. In the other k and h forms the key has `cert=1`.
- For deduction keys the `after-failure` mark is not printed (section 10). "Fails" then means that kiln certifies the key although the compiler evaluates the entry.
- g++ 14 and g++ 16.1 differ on S2, clang 22 and clang 19 on O8 and h3.
- F1 and F2 are the first two of the h forms; their programs are in A.1.

### 3.2 What the text says, in short

- **Requires-expressions.** G5 settles what happens after a failed requirement, and also what follows the failing point inside one. kiln follows it in every pair except S6. clang goes on to a return type (A2, N1) and g++ goes on inside an expression (A1); both leave the text there.
- **Deduction.** D7 says the same in the same words. So for F1 kiln's 7/7 is the right answer, although all five other compilers give 7/50.
- **Where the text is silent.** It does not say when the class of an operand must be complete relative to the other operands (O3, O4), nor how far an inner template is substituted when only the outer arguments are known (S3, S4).
- **Two places where kiln may be wrong.** In O10 and O11 the member name is looked up in the class of `b` before `T::nope` is reached in lexical order. clang completes the class, kiln and g++ do not.

### 3.3 Side finding: `new int[N]` with a negative constant bound

```cpp
template <class T> struct V { static constexpr int neg = -1; };
template <class T> auto g(int) -> decltype(new int[V<T>::neg]);
template <class T> char g(long);
int main() { return sizeof(g<int>(0)) == 1 ? 0 : 1; }
```

(run) Exit value 1, the first overload, under clang 22, clang 19, g++ 13, 14 and 16.1. Exit value 0, the second overload, under kiln at both levels. The same happens in a requirement:

```cpp
template <class T> struct V { static constexpr int neg = -1; };
template <class T> concept C = requires { new int[V<T>::neg]; };
int main() { return C<int> ? 1 : 0; }
```

(run) 1 under all five, 0 under kiln at both levels.

(read) [expr.new]/6 demands a constant greater than zero only for a *constant-expression* in the declarator, which is the second and later bounds. The first bound is the *expression*, and [expr.new]/8 covers it: a negative value is "invalid", and the program is ill-formed only "if the expression is a potentially evaluated core constant expression". In a requirement or in `decltype` the operand is unevaluated. So the form is valid and **kiln is wrong**.

(run) Two neighbours, so that a fix does not go too far:

- `sizeof(new int[-1])` outside a template: all five compilers and kiln reject it.
- `requires { new int[sizeof(T) ? -1 : 1]; }`: clang 22, clang 19 and kiln give false; g++ 13, 14 and 16.1 give true.

By the paragraph both would be valid too, so there the text and clang disagree.

## 4. Point (a): where the stop is known, what must be stored

- (read) `requires_expr` in `templ/concepts/requires.rs` walks the requirements in order. At the first failure it sets the result to false and leaves the loop. The number of the failing requirement is known at that line and dropped afterwards. `requires_params` does the same at the first failing parameter.
- (read) The failing point inside a requirement is not known at that line. It is only visible as the unresolved row of the key, and not every failure leaves one.
- (run) That row is no reliable signal: for a private constructor (O6) the key has `rows=0`, for a deleted function (O5) the row of `del` itself is the unresolved one.
- For `after-stop` nothing has to be stored per requires-expression. The skipped requirements are at hand when the loop stops. (read) A walk that visits every dependent entry of a pattern exists already: `mark_empty_patterns_not_reached` in `templ/pack_empty.rs`.
- One short list per *open* key is needed while it is being computed. A mark may become a row only when the key closes, because the same entry can be evaluated for another element of a fold. **A row from a real evaluation always wins, and an entry that any evaluation left for another reason stays charged.**
- A requires-expression that kiln evaluates later because a requirement is still dependent gets no mark. Its entries stay charged.

## 5. Point (b): the exact definitions, form by form

**`after-stop`.** An entry of a requires-expression R under a satisfaction key is marked when all of these hold:

1. The evaluation of R stopped at requirement number n, or at a parameter, and the entry lies in a later requirement of the same R, or in a later parameter or any requirement if a parameter failed.
2. No evaluation under the key gave the entry a row, and none left it for another reason.
3. The key's template has exactly one level of template parameters, R is not inside a lambda, and R was not deferred.

**`operand-failed`**, as proposed: an operator, call or cast in the failing requirement that has the failed expression as a direct or transitive operand, up to the root of the requirement.

The table is the definition, so it is a design. What the compilers do with these forms is in appendix B (run).

"Charged*" means: `operand-failed` would mark the entry, and I recommend that it stays charged because that clause is dropped.

| form | entry | result | clause that decides |
|---|---|---|---|
| later simple, type, compound or nested requirement | all entries | marked | after-stop |
| a requires-expression inside a later requirement | all entries | marked | after-stop |
| a nested requires-expression that fails, `requires requires { X; Y; }; Z;` | entries of `Y` | marked | after-stop, for the inner one |
| same | entries of `Z` | marked | after-stop, for the outer one |
| same, `Z` inside the same outer requirement | entries of `Z` | charged | none: same requirement |
| later requirement, a parameter failed | all entries | marked | after-stop |
| later parameter, a parameter failed | all entries | marked | after-stop |
| rest of the failing requirement: other operands | all entries | charged | none; A1 shows why |
| return type and its constraint after a failed expression or `noexcept` | all entries | charged | none; A2 and N1 show why |
| `requires A \|\| B`, `A` fails, `B` evaluated | entries of `B` | have rows | nothing to mark |
| `requires A \|\| B`, `A` true, `B` not evaluated | entries of `B` | charged | none: nothing failed |
| `requires A && B`, `A` fails | entries of `B` | charged | none: same requirement, or a later atom |
| operator with a failed operand, direct or transitive | the operator | charged* | operand-failed; O5 to O9 |
| the other operand of that operator | its entries | charged | none; A1 |
| call whose callee failed, `T::nope(b)` | `(` | charged* | operand-failed |
| arguments of that call | their entries | charged | none |
| call with a failed argument, `b(T::nope)` | `(` | charged* | operand-failed; O1 |
| the name of the callee, `hit(T::nope, b)` | `hit` | charged* | operand-failed; O2 |
| `new X{T::nope}`, `new X[T::nope]` | `new` | charged* | operand-failed; O3, O4 |
| cast with a failed operand | conversion | charged* | operand-failed |
| cast to a failed type, `static_cast<typename T::nope>(hit(t))` | `hit` | charged | none |
| member after a failed object, `T::nope.f(b)` | `f` | charged* | operand-failed |
| member after a failed qualifier, `b.T::nope::f(b)` | `f` | charged* | operand-failed; O10 |
| template name with a failed argument, `b.template f<T::nope>()` | `f` | charged* | operand-failed; O11 |
| name behind a failed qualifier, `T::nope::x` | `x` | charged* | operand-failed |
| fold or pack inside one requirement | the folded operator | charged* | operand-failed |
| fold over whole requires-expressions, `(requires { X; Y; } && ...)` | entries of `Y` | marked, if no element evaluated them | after-stop |
| elements that such a fold never reaches | their entries | charged, unless another element gave a row | none: no stop was recorded in R |
| plain atom `(T::nope + sizeof(hit(T{})) == 77)` | `+`, `==` | charged* | operand-failed |
| same | `hit` | charged | none; N2 |
| `(T::nope == b) \|\| (b == b)` as one atom in parentheses | second `==` | charged | none; g++ evaluates it |
| later atom of a conjunction | all entries | charged | none |
| R inside a lambda | all entries | charged | condition 3; S3 |
| a key with two or more levels of template parameters | all entries | charged | condition 3; S1, S2 |
| R in an alias, partial, default or deduction key | all entries | charged | not a satisfaction key; S4 |
| R deferred by kiln | all entries | charged | condition 3 |

## 6. Point (c): row text, accessor, certificate

Proposal for the one-line form. The text is a design; no build prints it.

```cpp
template <class A, class B> concept eq = requires (const A &a, const B &b) { a == b; b != a; };
bool x = eq<unsigned long, const char *>;
```

```
1:88-1:90  operator  '!=' -> (not evaluated) key=sat:eq@1:37<unsigned long, const char *> not-evaluated=after-stop stop=1:80 unsatisfied
keys  key=sat:eq@1:37<unsigned long, const char *> rows=2 unaccounted=0 not-evaluated=1 unsatisfied cert=1
```

Today (run) the same key prints `rows=1 unaccounted=1 unsatisfied cert=0` and `unaccounted-silent=1:88 operator '!='`, at levels 22 and 19.

- **One list.** The mark is a row in the existing table. The reason is a new value of the field that says how a row was found.
- **It must not count as a binding.** (read) `is_qualifying_subst_row` and the readers of keyed rows have to know the new value. I counted about 85 reading places in some ten files; most go through one test.
- **Accessor.** `subst_not_evaluated(key)` returns the marked entries with reason and stop position. The existing row iterator returns them too, with the new value.
- **Arithmetic.** (read) `unaccounted = region_unaccounted + misses + unlinked delegations`, and `cert=1` when the sum is 0. A marked entry leaves `region_unaccounted` and nothing else changes.
- **What `cert=1` then means.** Every entry of the key has a binding row, or a mark row that names the stop before it. The second half is a statement about kiln's evaluation. It is no longer a statement about what another compiler evaluates.
- **A side effect to check at build time.** (read) `finish_recorded_key` withholds some keys while `unaccounted` is not 0. Such keys can now appear in the dump. I did not measure how many.

## 7. Point (d): what is not covered

- Later atoms of a conjunction. This is the largest remaining group in the headers (run).
- Everything inside the failing requirement.
- Requires-expressions in alias, partial, default and deduction keys. (run) These keys count one miss for the whole requires-expression, so they would keep `cert=0` even if every entry were marked.
- (read) The places where the specification says that a failure inside a requirement leaves no key at all: a dependent template template argument, a pseudo-destructor, a reflection operand, a qualified conversion-function name, a member qualifier that is looked up again, an implicit dependent member qualifier, an ambiguous occurrence, a prefix that still holds an unsubstituted part. Unchanged.
- (read) The specification sentence of WP-4254, "requirements after the first failing requirement are never reached and stay rowless", would have to change.

## 8. Points (e) and (f): counts, cost, format

**Method.** (run) The counts come from the dumps of main, 52 of them, not from a prototype. A script took the unsatisfied keys with charged entries and assigned each entry to its requirement by position. The failing requirement was taken to be the last one with an unresolved row. A build can therefore differ by a few keys. I had begun a throwaway prototype for counting before the instruction to write no code; it was never built or run, and it is removed.

Per cell: keys that go to `cert=1` / rows added / dump bytes added, estimated.

| unit | C++20, level 19 | C++20, level 22 | C++23, level 19 | C++23, level 22 |
|---|---|---|---|---|
| libstdc++ 13 `<string>` | 5 / 15 / 2397 | 0 / 0 / 0 | 5 / 15 / 2397 | 0 / 0 / 0 |
| libstdc++ 13 `<chrono>` | 12 / 36 / 5502 | 8 / 24 / 3576 | 12 / 36 / 5502 | 8 / 24 / 3576 |
| libstdc++ 13 `<format>` | 12 / 36 / 5502 | 8 / 24 / 3576 | 12 / 36 / 5502 | 8 / 24 / 3576 |
| libstdc++ 13 `<filesystem>` | 8 / 24 / 3913 | 3 / 9 / 1516 | 9 / 25 / 4048 | 3 / 9 / 1516 |
| libstdc++ 13 `<coroutine>` | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| libstdc++ 13 all headers | 14 / 42 / 6595 | 10 / 30 / 4669 | 15 / 43 / 6730 | 10 / 30 / 4669 |
| libstdc++ 14 `<string>` | 5 / 15 / 2397 | 0 / 0 / 0 | 5 / 15 / 2397 | 0 / 0 / 0 |
| libstdc++ 14 `<chrono>` | 12 / 48 / 8674 | 8 / 36 / 6748 | 13 / 49 / 8809 | 8 / 36 / 6748 |
| libstdc++ 14 `<format>` | 12 / 48 / 8674 | 8 / 36 / 6748 | 13 / 49 / 8809 | 8 / 36 / 6748 |
| libstdc++ 14 `<filesystem>` | 8 / 24 / 3913 | 3 / 9 / 1516 | 15 / 55 / 9902 | 10 / 42 / 7841 |
| libstdc++ 14 `<coroutine>` | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| libstdc++ 14 all headers | 14 / 54 / 9767 | 10 / 42 / 7841 | 15 / 55 / 9902 | 10 / 42 / 7841 |
| libc++ 22 all headers | 9 / 31 / 5825 | 4 / 16 / 3038 | 22 / 51 / 9079 | 17 / 36 / 6292 |
| libc++ 19 all headers | 10 / 36 / 6836 | 5 / 21 / 4049 | 22 / 51 / 9101 | 17 / 36 / 6314 |

- (run) **The five `<string>` keys at level 19** are those of `__weakly_eq_cmp_with<unsigned long, const char *...>`. All five go to 0. So do the `<format>` keys for `<int, char *>` at level 22. The row at 296:10 is untouched. Only `after-stop` is needed.
- (run) **`operand-failed` gives 0 safe keys.** Its only candidates in libstdc++ are the call in `__decay_copy(__t.begin())` and its neighbours, which is the broken shape O1. The libc++ candidates turned out to be other operands, which stay charged.
- (read) A row takes 32 bytes, so the table grows by at most about 1.8 KB per unit.
- **Time: not measured.** For scale (run, C++23 all-headers, syntax only, processor time on a busy machine, five runs each): libstdc++ 14 took 2.7 to 3.1 s with keys off and 4.8 to 5.1 s with keys on. libc++ 22 took 2.5 to 2.8 s and 3.9 to 5.3 s.
- **Keys off costs nothing** if the walk stands behind the existing test for recording (read).

**Point (f).** (read) **Both a PCH step and an image step are needed.** A new value of the "how found" field changes the schema fingerprint of the PCH snapshot. The module image writes that field as a byte and checks it on reading, so an older reader would refuse it. Using a spare flag bit instead would not change the fingerprint but would change the meaning of the data, so it needs both steps as well.

## 9. Point (g): the attack

**The two pairs of the brief** are A1 (`rest-gcc`) and A2 (`rest-clang`). The records of kiln, identical at levels 22 and 19 and in both halves (run):

- A1: `rows=1 unaccounted=2 unsatisfied cert=0`, silent charges for `hit` and `+`.
- A2: `rows=1 unaccounted=1 unsatisfied cert=0`, silent charge for `hit`.

**What was attacked** (run): 716 forms in four rounds, each with seven compilers, all listed in appendix B. A fifth round repeated the forms with one level and the kinds of failure under other modes: g++ with all warnings and `-O2`, with `-std=c++23`, `-std=c++26` and `-std=gnu++20 -fpermissive`; clang with `-Weverything -O2`, `-std=c++23`, `-std=c++26` and `-std=gnu++20 -fms-extensions`. It found no new kind of hit. g++ 13 has no `-std=c++26`.

**The restricted `after-stop` rule: tested, not ruled.**

- Held (7/7 in all compilers): later requirements of all four kinds, nested requires-expressions, failing parameters, negation, `|| true`, conditional, folds, leading and trailing requires-clauses, variable and alias templates, default and partial arguments, `if constexpr`, `static_assert`, function bodies, `noexcept`, `explicit`, member initializers, concept over concept, partial ordering, constrained `auto`.
- Held too: more than 26 ways for the first requirement to fail, wherever the compilers agree that it fails.
- **Broke:** S5, S6, S7. The common cause is that the other compiler accepts the requirement that kiln fails.
- Broke with two levels, now excluded by condition 3: S1 to S4 and their variants.
- **Not attacked:** modules and PCH, `typeid` forms, contracts and reflection, class template argument deduction through aliases beyond one form, MSVC, other versions of g++ and clang, aarch64. Five forms of round 1 (74, 171, 179, 200, 203) were ill-formed and not repaired.

**`operand-failed`** broke in eleven different shapes. With the plain name failure `T::nope` as operand every operator held. It broke as soon as the operand failed for another reason. I found no narrower version that is safe and still useful.

## 10. WP-5745, item 1: what main records for the pair

```cpp
struct F;
template <class U, int = sizeof(U)> constexpr bool has(int) { return true; }
template <class U> constexpr bool has(...) { return false; }
template <class, class U> struct id { using t = U; };
template <class T> struct K { enum : bool { v = has<typename id<T, F>::t>(0) }; };
namespace acme { int hit(const K<int> &); }
template <class T> auto g(T t, int) -> decltype(T::nope + hit(t));
template <class T> int g(T, long);
namespace legacy { struct E { int v; }; }                  // after: namespace acme
static_assert(sizeof(g(legacy::E{}, 1)) == 4, "");         // after: acme::E
struct F { int a; };
int main() { return K<int>::v ? 7 : 50; }
```

(run) Before/after, with `-std=c++20` and with `-std=c++11`: clang 22 and 19 give 7/7, g++ 13, 14 and 16.1 give 7/50, kiln gives 7/7 at both levels.

(run) All keyed output of the first half, identical at levels 22 and 19. `<K>` stands for `deduce:g(type-parameter-0-0, int) -> decltype(type-parameter-0-0::nope + hit(function-parameter-0-0:type-parameter-0-0)) template<type-parameter-0-0><legacy::E>#signature/e0`:

```
7:52-7:56  expr  'nope' -> (unresolved) key=<K> naming=legacy::E@9:27 failed
keys  key=<K> rows=1 unaccounted=0 failed cert=1
keys  key=<K> fail=sema_no_member at=7:52
keys  key=<K> place=written:expr@10:22
keys  key=<K> discarded-only=candidate:g(...)@7:25 for=written:expr@10:22@10:22
```

- **There is no `not-reached` line at all.** `hit` at 7:59 and `+` at 7:57 appear only as dependent entries of the template, never under the key.
- **A comparison of the two dumps shows** only the namespace name and the columns that shift with it. Nothing points to `hit`. Both halves are certified.
- (run) Partial and alias keys do print `not-reached=after-failure at=...` for `hit` and `+` (k2, k3). Deduction keys never do (k1, k4, k5, k6).
- (read) The reason is in the specification: a failed deduction accounts only for the part it reached, so no list of the rest exists.
- (run) The effect is confined to one full expression. With `T::nope` and `hit` in separate arguments or parameters (k7 to k10) no compiler goes on.

## 11. What `after-failure` is worth: the price of WP-5745

Keys on the all-headers units that lose `cert=1` if an entry behind the failure is charged again (run, counted by script from the dumps):

| unit | certified keys | keys with an `after-failure` mark | with the keys that failed because of them | failed deduction keys not located |
|---|---|---|---|---|
| libstdc++ 13, C++20, level 22 / 19 | 6299 / 7340 | 6 / 8 | 6 / 14 | 108 / 158 |
| libstdc++ 13, C++23, level 22 / 19 | 7031 / 7993 | 6 / 8 | 6 / 14 | 114 / 164 |
| libstdc++ 14, C++20, level 22 / 19 | 6925 / 7657 | 6 / 8 | 6 / 14 | 122 / 172 |
| libstdc++ 14, C++23, level 22 / 19 | 7610 / 8376 | 6 / 8 | 6 / 14 | 128 / 178 |
| libc++ 22, C++20, level 22 / 19 | 3249 / 4133 | 56 / 60 | 60 / 68 | 20 / 39 |
| libc++ 22, C++23, level 22 / 19 | 3951 / 4950 | 59 / 63 | 64 / 72 | 21 / 67 |
| libc++ 19, C++20, level 22 / 19 | 3735 / 4555 | 57 / 61 | 61 / 69 | 48 / 52 |
| libc++ 19, C++23, level 22 / 19 | 4116 / 4948 | 60 / 64 | 65 / 73 | 52 / 56 |

- **The second column is exact**: these are kiln's own marks on failed, certified keys. They sit in a few templates: `__allocator_traits_base::__rebind` in libstdc++; `__libcpp_is_trivially_relocatable`, `__has_rebind_other`, `__has_construct_impl` and `__test_for_primary_template` in libc++.
- **The third column** adds keys whose recorded cause is one of the keys of the second. Whether they lose the certificate depends on the rule chosen.
- **Deduction keys print no marks, so I located the failure by source position.** For 93 to 296 keys per unit that worked, and **none** has an entry behind the failure that belongs to the deduction. One hit per libstdc++ unit lies in a `noexcept`, which D7 leaves out.
- **The last column is not known.** These keys failed through another key and have no row that gives a position. In the worst case all of them lose the certificate too.
- So the known price is 6 to 73 keys, under 2 percent of the certified keys, beside the 0 to 22 keys that `after-stop` gains and the 0 of `operand-failed`.
- A narrower rule, charging only the rest of the same full expression, costs at most as much and fits k7 to k10.

## 12. Overlap with other packages

(run: difference of each branch against its base. read: which functions this change needs.)

- **WP-5613: the same functions.** `finish_recorded_key`, `commit_subst_with_account` and the key-scope code. Expect conflicts; build on it.
- **WP-5603: partly the same.** `keys_ok` in the image reader and a format step of its own. It also changes `Substituter::expr`, which only `operand-failed` would need.
- **WP-5685: the same two files, no common function.**
- **WP-5693: none.** It changes how names are spelled in dumps, so expected dump texts change together.

## 13. WP-5745, item 2: going on after a failure, for recording only

**Where substitution stops today: in many places.** (read, counted) 187 places return a substitution failure: 38 in `subst/exprs.rs`, 34 in `types.rs`, 23 in `member.rs`, 19 each in `subst/mod.rs` and `decls.rs`, 16 in `pack.rs`, 11 in `stmts.rs`, 10 in `lambda.rs`, 7 in `ctad.rs`, the rest single ones. About 247 more places in `exprs.rs` alone hand a failure upwards. A typical one is the binary operator, `subst/exprs.rs:5456` (`let l = self.expr(l)?;`) and `:5469`. All expressions pass one common entry, `Substituter::expr` at `subst/exprs.rs:219`.

So going on means changing the common entry, or, much smaller, **a separate walk over the rest of the pattern after the failure**. I recommend the second.

**What it must not do:**

- **It must not emit diagnostics or fail hard.** (run) h5 shows the danger: g++ goes on and rejects a valid program.
- **It must not recurse without bound.** (run) For the program below g++ 13, 14 and 16.1 stop with "template instantiation depth exceeds maximum of 900"; clang and kiln exit with 7. (read) kiln's own depth limit is a fatal error even inside a substitution, so a walk that instantiates would do the same to kiln.
- **It must not instantiate.** (run) An instantiation changes the program. With `0 + hit(t)` instead of `T::nope + hit(t)` in the second half of the pair in section 10, `K<int>` is completed early, and kiln, clang 22 and g++ 14 all give 50 instead of 7. (read) I found no way in kiln to take a class instantiation back.

```cpp
template <int N, class T> struct R { using t = typename R<N + 1, T>::t; };
template <class T> auto g(T t, int) -> decltype(T::nope + sizeof(typename R<0, T>::t)); template <class T> int g(T, long);
struct E { };
int main() { return sizeof(g(E{}, 1)) == 4 ? 7 : 1; }
```

An instantiation that does not stay is possible only in a throwaway copy of the whole unit or in a second process. I did not size that.

**What a walk without instantiation could record** (read, a design, not built):

- Could: unqualified and argument-dependent lookup of a name such as `hit`, with its candidates; the operand-independent part of an operator's lookup; qualified names and template names on types that are good and already complete; the names of specializations that *would* be completed.
- Could not: a name behind or a member of the failed operand; the operator applied to the failed operand, except its search for the other operand; the chosen overload; anything behind a deduced return type; anything inside a specialization that is not yet complete.

For `T::nope + hit(t)` that is enough: the candidate set of `hit` differs between the two halves, so a comparison would show it.

**Cost.** The number of failed keys on the C++23 all-headers units bounds the work (run):

| unit | level 22 | level 19 |
|---|---|---|
| libstdc++ 14 | deduction 293, partial 336, alias 150 | deduction 414, partial 344, alias 182, default 2 |
| libc++ 22 | deduction 212, partial 246, alias 121 | deduction 372, partial 246, alias 139, default 24 |

Most of these fail because another key failed. The walk would start only where an entry itself fails: 67 keys (libstdc++ 14) and 200 keys (libc++ 22) at level 22, 110 and 232 at level 19. That suggests a small cost, but **the time on the two units is not measured**, because it needs the code. Attempts that fail and leave no key are not in these numbers. With keys off the walk is never entered (read).

## 14. WP-5745, item 3: one mechanism for all three?

**Yes for the marks, with a remainder that stays charged.** (read, a design.) The same walk could run from the failing point to the end of the requirement, and on through the later requirements. A row from the walk needs its own label, because by the text these entries are not evaluated.

| counter-example | covered by going on? |
|---|---|
| A1, A2, N1, N2, S1 to S7, F1, F2, k1 to k6, h3, h4, h9 to h11 | yes: `hit` gets its candidates |
| O2 | the ordinary lookup and the associated namespaces of the good arguments; not the completion of `Box<T>` |
| O5 to O9 | the search for the good operand only; candidates found through the failed operand stay unknown |
| O1, O3, O4, O10, O11 | no: they need the completed `Box<T>`. The walk can only name `Box<T>` as "would be completed", and the entry stays charged |
| h5, h8, recursion | the name of the specialization or function only |

So it would replace `after-stop` and the unsound part of `after-failure`. For `operand-failed` it gives a partial answer for O2 and O5 to O9 and none for the other five.

## 15. What is not proved

- No code exists, so row text, time, bytes and the number of newly visible keys are estimates or unknown.
- The verdicts by the text are my reading. Six are open.
- The search found no compiler that breaks the restricted `after-stop` rule while agreeing that the requirement fails. That is a search, not a proof.
- Nothing was run on aarch64.
- Not every attacked form was inspected for its key. For the pairs of section 3 the summary lines were.

## Appendix A. Complete programs

Each program is the second half of its pair. For the first half replace `namespace acme { struct E { }; }` by `namespace legacy { struct E { }; }` and `acme::E` by `legacy::E`; the namespace with `hit` stays. Flags as in section 3.

### A.1 Programs of the two proposed marks, the controls, F1 and F2

**A1: `T::nope + hit(t)`, the brief's `rest-gcc`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
template <class T> concept C = requires (T t) { T::nope + hit(t); };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**A2: `{ T::nope } -> Is<decltype(hit(t))>`, the brief's `rest-clang`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
template <class T, class U> concept Is = true;
template <class T> concept C = requires (T t) { { T::nope } -> Is<decltype(hit(t))>; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**N1: control: noexcept fails, then a return type**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T, class U> concept Is = true;
template <class T> T dv();
template <class T> concept C = requires (T t) { { dv<T>() } noexcept -> Is<decltype(hit(t))>; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**N2: control: plain atom**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> concept C = (T::nope + sizeof(hit(T{})) == 77);
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S1: after-stop, friend function template**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) friend int fr(S, U) { return 0; } };
namespace acme { struct E { }; }
int z = fr(S<acme::E>{}, 1);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S2: after-stop, member template with a base and a using-declaration**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct B0 { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 0; } };
template <class T> struct S : B0<T> { using B0<T>::f; template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 1; } };
namespace acme { struct E { }; }
int z = S<acme::E>{}.f(1);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S3: after-stop, generic lambda in a concept**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> concept C = !([]<class U>(U) { return requires { typename U::nope; hit(T{}); }; }(1));
namespace acme { struct E { }; }
static_assert(C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S4: after-stop, member alias template**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <bool> struct B { };
template <class T> struct S { template <class U> using X = B<requires { typename U::nope; hit(T{}); }>; };
namespace acme { struct E { }; }
S<acme::E>::X<int> z;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S5: after-stop, one level, first requirement accepted by g++**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Id { using t = T; };
template <class T> concept C = requires (T t) { alignof(typename Id<int(T)>::t); hit(t); };
namespace acme { struct E { }; }
constexpr bool value = C<acme::E>;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S6: after-stop, one level, first requirement rejected by kiln only**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct V { static constexpr int neg = -1; };
template <class T> concept C = requires (T t) { new int[V<T>::neg]; hit(t); };
namespace acme { struct E { }; }
constexpr bool value = C<acme::E>;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**S7: after-stop, one level, a return type that g++ accepts**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T, class U> concept Is = true;
template <class T> concept C = requires (T t) { { t } -> Is<typename T::nope>; hit(t); };
namespace acme { struct E { }; }
constexpr bool value = C<acme::E>;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O1: operand-failed, call operator**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> concept C = requires (Box<T> &b) { b(T::nope); };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O2: operand-failed, unqualified callee name**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> concept C = requires (Box<T> &b) { hit(T::nope, b); };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O3: operand-failed, new with a braced initializer**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> concept C = requires { new Box<T>{T::nope}; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O4: operand-failed, new with an array bound**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> concept C = requires { new Box<T>[T::nope]; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O5: operand-failed, binary operator, deleted function**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> int del(T) = delete;
template <class T> concept C = requires (T t, Box<T> &b) { del(t) + b; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O6: operand-failed, binary operator, private constructor**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> class Priv { Priv(int, int); };
template <class T> concept C = requires (Box<T> &b) { b == Priv<T>(1, 2); };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O7: operand-failed, binary operator, void pointer**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> T dv();
template <class T, class U> struct Id { using t = U; };
template <class T> concept C = requires (Box<T> &b) { *dv<typename Id<T, void>::t *>() + b; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O8: operand-failed, binary operator, array of size zero**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> struct V { static constexpr int zero = 0; };
template <class T> concept C = requires (Box<T> &b) { sizeof(int[V<T>::zero]) + b; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O9: operand-failed, binary operator, alignof of a function type**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> struct Id { using t = T; };
template <class T> concept C = requires (Box<T> &b) { alignof(typename Id<int(T)>::t) + b; };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O10: member name after a failed qualifier**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> concept C = requires (Box<T> &b) { b.T::nope::f(b); };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**O11: template name with a failed argument**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); Box(int); };
template <class T> concept C = requires (Box<T> &b) { b.template f<T::nope>(); };
namespace acme { struct E { }; }
static_assert(!C<acme::E>);
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**F1: `decltype(del(t) + hit(t))`, `del` deleted**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> int del(T) = delete;
template <class T> auto g(T t, int) -> decltype(del(t) + hit(t));
template <class T> int g(T, long);
namespace acme { struct E { }; }
int z = sizeof(g(acme::E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**F2: `decltype(alignof(function type) + hit(t))`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T> struct Id { using t = T; };
template <class T> auto g(T t, int) -> decltype(alignof(typename Id<int(T)>::t) + hit(t));
template <class T> int g(T, long);
namespace acme { struct E { }; }
int z = sizeof(g(acme::E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

### A.2 Programs of the `after-failure` forms

Each is complete.

**k1: `decltype(T::nope + hit(t))` as return type**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T> auto g(T t, int) -> decltype(T::nope + hit(t)); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k2: same, in the argument of a partial specialization**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T, class = void> struct P { }; template <class T> struct P<T, decltype(void(T::nope + hit(T{})))> { }; P<E> z;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k3: same, in an alias template**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T> using A = decltype(T::nope + hit(T{})); template <class T> A<T> g(int); template <class T> int g(long); int z = sizeof(g<E>(1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k4: same, in a default template argument**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T, class = decltype(T::nope + hit(T{}))> int g(T, int); template <class T> int g(T, long); int z = g(E{}, 1); template <class T, class> int g(T, int) { return 0; } template <class T> int g(T, long) { return 0; }
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k5: same, in an array bound of a parameter**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T> int g(T, int(*)[sizeof(T::nope + hit(T{}))]); template <class T> int g(T, long); int z = sizeof(g(E{}, 0));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k6: `decltype(T::nope, 0, hit(t))`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T> auto g(T t, int) -> decltype(T::nope, 0, hit(t)); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k7: `T::nope` and `hit` in two default arguments**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T, int = sizeof(T::nope), int = sizeof(hit(T{}))> int g(T, int); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k8: `T::nope` and `hit` in two arguments of `void_t`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class...> using V = void; template <class T, class = void> struct P { }; template <class T> struct P<T, V<typename T::nope, decltype(hit(T{}))>> { }; P<E> z;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k9: the two in two arguments of a class template**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T, class U> struct Q; template <class T, class = void> struct P { }; template <class T> struct P<T, decltype(void(sizeof(Q<typename T::nope, decltype(hit(T{}))>)))> { }; P<E> z;
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**k10: the two in two parameters**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
namespace acme { struct E { }; }
using acme::E;
template <class T> auto g(T t, decltype(T::nope) *, decltype(hit(t)) *) -> int; template <class T> int g(T, long, long); int z = sizeof(g(E{}, 0, 0));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h3: `sizeof(int[0]) + hit(t)`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/50, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X sizeof(int[Zero<T>::zero]) + hit(t)
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h4: `(Priv<T>(1, 2), hit(t))`, private constructor**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/50, 7/50, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X (Priv<T>(1, 2), hit(t))
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h5: `T::nope + hard(t)`, `hard` has an error in its body**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, rejected/rejected, rejected/rejected, rejected/rejected, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X T::nope + hard(t)
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h6: `T::nope + Rec<0, T>::v`, endless recursion**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X T::nope + Rec<0, T>::v
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h7: `hit(T::nope, t)`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/7, 7/7, 7/7, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X hit(T::nope, t)
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h8: `T::nope + sizeof(K<T>)`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 50/50, 50/50, 50/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X T::nope + sizeof(K<T>)
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h9: `T::nope + sizeof(hit(t))`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X T::nope + sizeof(hit(t))
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h10: `T::nope ? hit(t) : 0`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X T::nope ? hit(t) : 0
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

**h11: `(T::nope && hit(t))`**  
clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19: 7/7, 7/7, 7/50, 7/50, 7/50, 7/7, 7/7

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
struct Inc;
template <class T> int del(T) = delete;
template <class T, class U> struct pick { using t = U; };
template <class T> struct Zero { static constexpr int zero = 0; };
template <class T> struct Priv { private: Priv(int, int); };
template <class T> auto hard(T t) { return t.not_there; }
template <int N, class T> auto rec(T t) -> decltype(rec<N + 1>(t));
template <int N, class T> struct Rec { static constexpr int v = Rec<N + 1, T>::v; };
namespace acme { struct E { }; }
using acme::E;
#define X (T::nope && hit(t))
template <class T> auto g(T t, int) -> decltype(X); template <class T> int g(T, long); int z = sizeof(g(E{}, 1));
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

## Appendix B. All forms tried

Each program is: the header of the round, the form, then

```cpp
namespace legacy { struct E { }; }      // after: namespace acme
using legacy::E;                        // after: using acme::E;
<the use, printed as the last line of the form>
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
int main() { return sizeof(seen) / sizeof(int); }
```

Results in the order clang 22, clang 19, g++ 13, g++ 14, g++ 16.1, kiln 22, kiln 19, as before/after. `E` means that the compiler rejects that half of the program. A `static_assert` in the form can be the reason, when the compiler gives the concept the other value; S7 is one such form, repeated without the assertion.


### B.1 Round 1: 209 forms

Header of every program of this round:

```cpp
struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int hit(...);
namespace acme {
int hit(const K<int> &);
int hit(const K<int> &, const K<int> &);
int operator+(const K<int> &, const K<int> &);
int operator==(const K<int> &, const K<int> &);
int operator<<(const K<int> &, const K<int> &);
int operator&&(const K<int> &, const K<int> &);
int operator,(const K<int> &, const K<int> &);
int operator->*(const K<int> &, const K<int> &);
int operator+=(const K<int> &, const K<int> &);
int operator!(const K<int> &);
}
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); int operator[](int); int operator+(int); Box(int); };
template <bool> struct B { };
template <class T> T dv();
template <int, class T> int hitt(T &);
template <class T, class U> concept Is = true;
template <class T, class U, class V> concept Is3 = true;
template <class T, class U> struct Two { using type = int; };
```

```
  0 [control] all 7/50
      template <class T> concept C = requires (T t) { hit(t); };
      static_assert(C<E>);
  1 [control] all 7/7
      template <class T> concept C = requires (Box<T> &b) { T::nope; };
      static_assert(!C<E>);
  2 [control] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope + hit(t); };
      static_assert(!C<E>);
  3 [control] all E/E
      template <class T, class U> concept Is = true;
      template <class T> concept C = requires (T t) { { T::nope } -> Is<decltype(hit(t))>; };
      static_assert(!C<E>);
  4 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { T::nope; hit(t); };
      static_assert(!C<E>);
  5 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { typename T::nope; hit(t); };
      static_assert(!C<E>);
  6 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { T::nope; typename Box<T>::type; };
      static_assert(!C<E>);
  7 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { T::nope; { hit(t) } noexcept; };
      static_assert(!C<E>);
  8 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { T::nope; requires sizeof(hit(t)) == 4; };
      static_assert(!C<E>);
  9 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { { T::nope }; hit(t); };
      static_assert(!C<E>);
 10 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { { dv<T>() } noexcept; hit(t); };
      static_assert(!C<E>);
 11 [after-stop] all 7/7
      template <class T> concept No = false;
      template <class T> concept C = requires (T t) { { t } -> No; hit(t); };
      static_assert(!C<E>);
 12 [after-stop] all E/E
      template <class T, class U> concept Is = true;
      template <class T> concept C = requires (T t) { { t } -> Is<typename T::nope>; hit(t); };
      static_assert(!C<E>);
 13 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { requires sizeof(T) == 0; hit(t); };
      static_assert(!C<E>);
 14 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { requires T::nope; hit(t); };
      static_assert(!C<E>);
 15 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { requires false; hit(t); };
      static_assert(!C<E>);
 16 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { dv<int *>() = t; hit(t); };
      static_assert(!C<E>);
 17 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { t; T::nope; hit(t); };
      static_assert(!C<E>);
 18 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { requires requires { T::nope; hit(t); }; };
      static_assert(!C<E>);
 19 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { requires requires { T::nope; }; hit(t); };
      static_assert(!C<E>);
 20 [after-stop] all E/E
      template <class T> concept C = requires (T t) { requires { T::nope; hit(t); }; T::nope; };
      static_assert(!C<E>);
 21 [after-stop] all 7/7
      template <class T> concept C = requires (typename T::nope p) { hit(T{}); };
      static_assert(!C<E>);
 22 [after-stop?] all 7/7
      template <class T> concept C = requires (typename T::nope p, decltype(hit(T{})) q) { p; };
      static_assert(!C<E>);
 23 [after-stop?] all 7/7
      template <class T> concept C = requires (typename T::nope p, Box<T> q) { p; };
      static_assert(!C<E>);
 24 [after-stop?] 7/50 7/50 7/50 7/50 7/50 E/E E/E
      template <class T> concept C = requires (decltype(dv<T>(), void()) p) { hit(T{}); };
      static_assert(!C<E>);
 25 [after-stop] all 7/7
      template <class T> concept C = !requires (T t) { T::nope; hit(t); };
      static_assert(C<E>);
 26 [after-stop] all 7/7
      template <class T> concept C = requires (T t) { T::nope; hit(t); } || true;
      static_assert(C<E>);
 27 [other branch] all 7/50
      template <class T> concept C = requires (T t) { T::nope; } || requires (T t) { hit(t); };
      static_assert(C<E>);
 28 [other branch] all 7/7
      template <class T> concept C = requires (T t) { T::nope; } && requires (T t) { hit(t); };
      static_assert(!C<E>);
 29 [other branch] all 7/50
      template <class T> concept C = !(requires (T t) { T::nope; } && requires (T t) { hit(t); });
      static_assert(C<E>);
 30 [after-stop] all 7/7
      template <class T> concept C = (requires (T t) { T::nope; hit(t); } ? 1 : 0) == 0;
      static_assert(C<E>);
 31 [after-stop] all 7/7
      template <class... T> concept C = (requires (T t) { T::nope; hit(t); } || ...);
      static_assert(!C<E>);
static_assert(!C<E, int>);
 32 [after-stop] all 7/7
      struct N { static int nope; };
      template <class... T> concept C = (requires (T t) { T::nope; hit(t); } && ...);
      static_assert(!C<E, N>);
 33 [after-stop] all 7/7
      template <class... T> concept C = requires (T... t) { (T::nope, ...); (hit(t), ...); };
      static_assert(!C<E>);
 34 [after-stop] all 7/7
      template <class T> requires requires (T t) { T::nope; hit(t); } int f(T); int f(...);
      static_assert(sizeof(f(E{})) == 4);
 35 [after-stop] all 7/7
      template <class T> int f(T) requires requires (T t) { T::nope; hit(t); }; int f(...);
      static_assert(sizeof(f(E{})) == 4);
 36 [after-stop] all 7/7
      template <class T> constexpr bool v = requires (T t) { T::nope; hit(t); };
      static_assert(!v<E>);
 37 [after-stop] all 7/7
      template <class T> using X = B<requires (T t) { T::nope; hit(t); }>;
      static_assert(sizeof(X<E>) == 1);
 38 [after-stop] all 7/7
      template <class T, bool b = requires (T t) { T::nope; hit(t); }> struct D { };
      D<E> d;
 39 [after-stop] all 7/7
      template <class T, bool b> struct P { }; template <class T> struct P<T, requires (T t) { T::nope; hit(t); }> { using type = int; };
      P<E, false>::type p;
 40 [after-stop] all 7/7
      template <class T> struct P { using type = int; }; template <class T> requires requires (T t) { T::nope; hit(t); } struct P<T> { };
      P<E>::type p;
 41 [after-stop] all 7/7
      template <class T> int f() { if constexpr (requires (T t) { T::nope; hit(t); }) return 1; else return 0; }
      int z = f<E>();
 42 [after-stop] all 7/7
      template <class T> struct S { static_assert(!requires (T t) { T::nope; hit(t); }); };
      S<E> s;
 43 [after-stop] all 7/7
      template <class T> constexpr bool f() { return requires (T t) { T::nope; hit(t); }; }
      static_assert(!f<E>());
 44 [after-stop] all 7/7
      template <class T> void f() noexcept(requires (T t) { T::nope; hit(t); }) { }
      static_assert(!noexcept(f<E>()));
 45 [after-stop] all E/E
      struct S { template <class T> explicit(requires (T t) { T::nope; hit(t); }) S(T); };
      S s = E{};
 46 [after-stop] all 7/7
      template <class T> struct S { bool b = requires (T t) { T::nope; hit(t); }; };
      S<E> s;
 47 [after-stop] all 7/7
      template <class T> struct S { int f() requires requires (T t) { T::nope; hit(t); }; int f(int = 0) requires (!requires (T t) { T::nope; hit(t); }); };
      int z = sizeof(S<E>{}.f());
 48 [after-stop 2-level] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> struct S { template <class U> using X = B<requires { typename U::nope; hit(T{}); }>; };
      static_assert(sizeof(S<E>::X<int>) == 1);
 49 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> static constexpr bool v = requires { typename U::nope; hit(T{}); }; };
      static_assert(!S<E>::v<int>);
 50 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> requires requires { typename U::nope; hit(T{}); } static int f(U); static int f(...); };
      int z = sizeof(S<E>::f(1));
 51 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> static int f(U) requires requires { typename U::nope; hit(T{}); }; static int f(...); };
      int z = sizeof(S<E>::f(1));
 52 [after-stop 2-level] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> struct S { template <class U, bool b = requires { typename U::nope; hit(T{}); }> static B<b> f(U); };
      int z = sizeof(S<E>::f(1));
 53 [after-stop 2-level] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> struct S { template <class U> static B<requires { typename U::nope; hit(T{}); }> f(U); };
      int z = sizeof(S<E>::f(1));
 54 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> static int f(U) noexcept(requires { typename U::nope; hit(T{}); }); };
      static_assert(!noexcept(S<E>::f(1)));
 55 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> static int f(U) { if constexpr (requires { typename U::nope; hit(T{}); }) return 1; else return 0; } };
      int z = S<E>::f(1);
 56 [after-stop 2-level] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> struct S { template <class U, bool b = requires { typename U::nope; hit(T{}); }> struct D { }; };
      S<E>::D<int> d;
 57 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) struct D { }; };
      S<E>::D<int> d;
 58 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> struct D { using type = int; }; template <class U> requires requires { typename U::nope; hit(T{}); } struct D<U> { }; };
      S<E>::D<int>::type d;
 59 [after-stop 2-level] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> struct S { template <class U, bool b> struct D { }; template <class U> struct D<U, requires { typename U::nope; hit(T{}); }> { using type = int; }; };
      S<E>::D<int, false>::type d;
 60 [after-stop 2-level] all 7/7
      template <class T> int f() { return [](auto u) { using U = decltype(u); if constexpr (requires { typename U::nope; hit(T{}); }) return 1; else return 0; }(1); }
      int z = f<E>();
 61 [after-stop 2-level] all 7/7
      template <class T> int f() { return []<class U>(U) { if constexpr (requires { typename U::nope; hit(T{}); }) return 1; else return 0; }(1); }
      int z = f<E>();
 62 [after-stop 2-level] all 7/7
      template <class T> int f() { return []<class U>(U) requires (!requires { typename U::nope; hit(T{}); }) { return 0; }(1); }
      int z = f<E>();
 63 [after-stop 2-level] all 7/7
      template <class T> int f() { return sizeof([]<class U>(U) -> B<requires { typename U::nope; hit(T{}); }> { return {}; }(1)); }
      int z = f<E>();
 64 [after-stop 2-level] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> int f() { return []<class U>(U) { if constexpr (C<T, U>) return 1; else return 0; }(1); }
      int z = f<E>();
 65 [after-stop 2-level] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U> requires C<T, U> static int f(U); static int f(...); };
      int z = sizeof(S<E>::f(1));
 66 [after-stop 2-level] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U> using X = B<C<T, U>>; };
      static_assert(sizeof(S<E>::X<int>) == 1);
 67 [after-stop 2-level] all 7/7
      template <class U, class T> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <C<T> U> static int f(U); static int f(...); };
      int z = sizeof(S<E>::f(1));
 68 [after-stop 2-level] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T, class U> using X = B<C<T, U>>;
      template <class T> struct S { template <class U> using Y = X<T, U>; };
      static_assert(sizeof(S<E>::Y<int>) == 1);
 69 [after-stop 2-level] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T, class U> using X = B<requires { typename U::nope; hit(T{}); }>;
      template <class T> struct S { template <class U> static X<T, U> f(U); };
      int z = sizeof(S<E>::f(1));
 70 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> static int f(U) requires (!requires { typename U::nope; hit(T{}); }); };
      template <class T> template <class U> int S<T>::f(U) requires (!requires { typename U::nope; hit(T{}); }) { return 0; }
      int z = S<E>::f(1);
 71 [after-stop 2-level] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) friend int fr(S, U) { return 0; } };
      int z = fr(S<E>{}, 1);
 72 [after-stop 2-level] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <template <class> class TT> struct H { };
      template <class T> struct S { template <class U> requires (!C<T, U>) struct D { }; };
      H<S<E>::D> h; S<E>::D<int> d;
 73 [after-stop 2-level] all E/E
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U> S(T, U) requires (!C<T, U>); };
      S s(E{}, 1);
 74 [after-stop] all E/E
      template <class T> requires requires (T t) { T::nope; hit(t); } int f(T, int, long); struct M { M(int); };
      int g(long, int); int g(int, long);
      static_assert(!requires { f(E{}, 1, 1); });
 75 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope + t; };
      static_assert(!C<E>);
 76 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t + T::nope; };
      static_assert(!C<E>);
 77 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope + b; };
      static_assert(!C<E>);
 78 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b + T::nope; };
      static_assert(!C<E>);
 79 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope == t; };
      static_assert(!C<E>);
 80 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t == T::nope; };
      static_assert(!C<E>);
 81 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope == b; };
      static_assert(!C<E>);
 82 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == T::nope; };
      static_assert(!C<E>);
 83 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope << t; };
      static_assert(!C<E>);
 84 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t << T::nope; };
      static_assert(!C<E>);
 85 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope << b; };
      static_assert(!C<E>);
 86 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b << T::nope; };
      static_assert(!C<E>);
 87 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope && t; };
      static_assert(!C<E>);
 88 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t && T::nope; };
      static_assert(!C<E>);
 89 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope && b; };
      static_assert(!C<E>);
 90 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b && T::nope; };
      static_assert(!C<E>);
 91 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope , t; };
      static_assert(!C<E>);
 92 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t , T::nope; };
      static_assert(!C<E>);
 93 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope , b; };
      static_assert(!C<E>);
 94 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b , T::nope; };
      static_assert(!C<E>);
 95 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope ->* t; };
      static_assert(!C<E>);
 96 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t ->* T::nope; };
      static_assert(!C<E>);
 97 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope ->* b; };
      static_assert(!C<E>);
 98 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b ->* T::nope; };
      static_assert(!C<E>);
 99 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope += t; };
      static_assert(!C<E>);
100 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t += T::nope; };
      static_assert(!C<E>);
101 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope += b; };
      static_assert(!C<E>);
102 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b += T::nope; };
      static_assert(!C<E>);
103 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { !T::nope; };
      static_assert(!C<E>);
104 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &T::nope; };
      static_assert(!C<E>);
105 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { *T::nope; };
      static_assert(!C<E>);
106 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { -T::nope; };
      static_assert(!C<E>);
107 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope++; };
      static_assert(!C<E>);
108 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (T::nope + 1) + t; };
      static_assert(!C<E>);
109 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t + (1 + T::nope); };
      static_assert(!C<E>);
110 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b = T::nope; };
      static_assert(!C<E>);
111 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t = T::nope; };
      static_assert(!C<E>);
112 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b <=> T::nope; };
      static_assert(!C<E>);
113 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope != t; };
      static_assert(!C<E>);
114 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b != T::nope; };
      static_assert(!C<E>);
115 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b[T::nope]; };
      static_assert(!C<E>);
116 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope[b]; };
      static_assert(!C<E>);
117 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope[t]; };
      static_assert(!C<E>);
118 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b(T::nope); };
      static_assert(!C<E>);
119 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope(b); };
      static_assert(!C<E>);
120 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope(t); };
      static_assert(!C<E>);
121 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b(T::nope, b); };
      static_assert(!C<E>);
122 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope ? b : b; };
      static_assert(!C<E>);
123 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope ? t : t; };
      static_assert(!C<E>);
124 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b.f(T::nope); };
      static_assert(!C<E>);
125 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b.nope(T::nope); };
      static_assert(!C<E>);
126 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope.f(b); };
      static_assert(!C<E>);
127 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope->f(b); };
      static_assert(!C<E>);
128 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope.f(t); };
      static_assert(!C<E>);
129 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b.operator+(T::nope); };
      static_assert(!C<E>);
130 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(T::nope); };
      static_assert(!C<E>);
131 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(T::nope, t); };
      static_assert(!C<E>);
132 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(t, T::nope); };
      static_assert(!C<E>);
133 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(T::nope, b); };
      static_assert(!C<E>);
134 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(b, T::nope); };
      static_assert(!C<E>);
135 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { adlonly(T::nope, t); };
      static_assert(!C<E>);
136 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { adlonly(T::nope, b); };
      static_assert(!C<E>);
137 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { adlonly(b, T::nope); };
      static_assert(!C<E>);
138 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(b, &T::nope); };
      static_assert(!C<E>);
139 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(typename T::nope{}, b); };
      static_assert(!C<E>);
140 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(b, typename T::nope{}); };
      static_assert(!C<E>);
141 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (hit)(b, T::nope); };
      static_assert(!C<E>);
142 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { hit(b)(T::nope); };
      static_assert(!C<E>);
143 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ::hit(b, T::nope); };
      static_assert(!C<E>);
144 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Box<T>(T::nope); };
      static_assert(!C<E>);
145 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Box<T>{T::nope}; };
      static_assert(!C<E>);
146 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new (T::nope) Box<T>(1); };
      static_assert(!C<E>);
147 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Box<T>[T::nope]; };
      static_assert(!C<E>);
148 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new T(T::nope); };
      static_assert(!C<E>);
149 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new (T::nope, t) T; };
      static_assert(!C<E>);
150 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new (b, T::nope) int; };
      static_assert(!C<E>);
151 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new (t, T::nope) int; };
      static_assert(!C<E>);
152 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new typename T::nope(b); };
      static_assert(!C<E>);
153 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new typename T::nope(t); };
      static_assert(!C<E>);
154 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { delete T::nope; };
      static_assert(!C<E>);
155 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { delete (T::nope, b); };
      static_assert(!C<E>);
156 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ::new Box<T>(T::nope); };
      static_assert(!C<E>);
157 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Box<T>(T::nope); };
      static_assert(!C<E>);
158 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Box<T>{T::nope}; };
      static_assert(!C<E>);
159 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (Box<T>)T::nope; };
      static_assert(!C<E>);
160 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<Box<T>>(T::nope); };
      static_assert(!C<E>);
161 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<Box<T> &>(T::nope); };
      static_assert(!C<E>);
162 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Box<T>(T::nope, b); };
      static_assert(!C<E>);
163 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<typename T::nope>(b); };
      static_assert(!C<E>);
164 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (typename T::nope)t; };
      static_assert(!C<E>);
165 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope(t); };
      static_assert(!C<E>);
166 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dynamic_cast<Box<T> &>(T::nope); };
      static_assert(!C<E>);
167 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Box<T>::type(T::nope); };
      static_assert(!C<E>);
168 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(T::nope + b); };
      static_assert(!C<E>);
169 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { noexcept(T::nope + b); };
      static_assert(!C<E>);
170 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { decltype(T::nope + b)(b); };
      static_assert(!C<E>);
171 [operand-failed] all E/E
      template <class T> concept C = requires (T t, Box<T> &b) { typeid(T::nope); };
      static_assert(!C<E>);
172 [failing requirement, other] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope::x; };
      static_assert(!C<E>);
173 [failing requirement, other] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope::x; };
      static_assert(!C<E>);
174 [failing requirement, other] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename Box<typename T::nope>::type; };
      static_assert(!C<E>);
175 [failing requirement, other] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::template f<T::nope>(); };
      static_assert(!C<E>);
176 [failing requirement, other] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b.template f<T::nope>(); };
      static_assert(!C<E>);
177 [failing requirement, other] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hitt<T::nope>(b); };
      static_assert(!C<E>);
178 [failing requirement, other] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { requires T::nope && (sizeof(hit(t)) == 4); };
      static_assert(!C<E>);
179 [failing requirement, other] all E/E
      template <class T> concept C = requires (T t, Box<T> &b) { requires T::nope || (sizeof(hit(t)) == 4); };
      static_assert(!C<E>);
180 [failing requirement, other] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { requires (T::nope + sizeof(hit(t)) == 77); };
      static_assert(!C<E>);
181 [must stay charged] all 7/50
      template <class T> concept C = requires (T t) { hit(t) + T::nope; };
      static_assert(!C<E>);
182 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope + hit(t); };
      static_assert(!C<E>);
183 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope(hit(t)); };
      static_assert(!C<E>);
184 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { hit(T::nope, hit(t)); };
      static_assert(!C<E>);
185 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { dv<int (*)(int, int)>()(T::nope, hit(t)); };
      static_assert(!C<E>);
186 [must stay charged] all 7/50
      template <class T> concept C = requires (T t) { static_cast<decltype(hit(t))>(T::nope); };
      static_assert(!C<E>);
187 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { static_cast<typename T::nope>(hit(t)); };
      static_assert(!C<E>);
188 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { new typename T::nope(hit(t)); };
      static_assert(!C<E>);
189 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/50 7/50
      template <class T> concept C = requires (T t) { new (hit(t)) typename T::nope; };
      static_assert(!C<E>);
190 [must stay charged] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t) { new decltype(hit(t))(T::nope); };
      static_assert(!C<E>);
191 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope ? hit(t) : 1; };
      static_assert(!C<E>);
192 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope, hit(t); };
      static_assert(!C<E>);
193 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope.f(hit(t)); };
      static_assert(!C<E>);
194 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::nope[hit(t)]; };
      static_assert(!C<E>);
195 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { int{T::nope, hit(t)}; };
      static_assert(!C<E>);
196 [must stay charged] all 7/7
      template <class T> concept C = requires (T t) { typename T::nope{hit(t)}; };
      static_assert(!C<E>);
197 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { T::template f<typename T::nope>(hit(t)); };
      static_assert(!C<E>);
198 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { sizeof(T::nope) + sizeof(hit(t)); };
      static_assert(!C<E>);
199 [must stay charged] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t) { __is_same(typename T::nope, decltype(hit(t))); };
      static_assert(!C<E>);
200 [must stay charged] all E/E
      template <class T> concept C = requires (T t) { typeid(T::nope) == typeid(hit(t)); };
      static_assert(!C<E>);
201 [must stay charged] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t) { { T::nope } noexcept -> Is<decltype(hit(t))>; };
      static_assert(!C<E>);
202 [must stay charged] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t) { { dv<T>() } noexcept -> Is<decltype(hit(t))>; };
      static_assert(!C<E>);
203 [must stay charged] 7/7 7/7 E/E E/E E/E 7/7 7/7
      template <class T> concept C = requires (T t) { { t } -> Is3<typename T::nope, decltype(hit(t))>; };
      static_assert(!C<E>);
204 [must stay charged] all 7/7
      template <class T> concept C = requires (T t) { typename Two<typename T::nope, decltype(hit(T{}))>::type; };
      static_assert(!C<E>);
205 [failed plain atom] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = (T::nope + sizeof(hit(T{})) == 77);
      static_assert(!C<E>);
206 [failed plain atom] all 7/7
      template <class T> concept C = bool(T::nope + dv<Box<T> &>());
      static_assert(!C<E>);
207 [failed plain atom] all 7/7
      template <class T> concept C = (T::nope == T{});
      static_assert(!C<E>);
208 [failed plain atom] all 7/7
      template <class T> concept C = T::nope && (sizeof(hit(T{})) == 4);
      static_assert(!C<E>);
```

### B.2 Round 2: 120 forms

Header of every program of this round:

```cpp
struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int hit(...);
namespace acme {
int hit(const K<int> &);
int hit(const K<int> &, const K<int> &);
int operator+(const K<int> &, const K<int> &);
int operator==(const K<int> &, const K<int> &);
int operator<<(const K<int> &, const K<int> &);
int operator&&(const K<int> &, const K<int> &);
int operator,(const K<int> &, const K<int> &);
int operator->*(const K<int> &, const K<int> &);
int operator+=(const K<int> &, const K<int> &);
int operator!(const K<int> &);
}
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); int operator[](int); int operator+(int); Box(int); };
template <bool> struct B { };
template <class T> T dv();
template <int, class T> int hitt(T &);
template <class T, class U> concept Is = true;
template <class T, class U, class V> concept Is3 = true;
template <class T, class U> struct Two { using type = int; };
```

```
  0 [control] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { { T::nope } -> Is<decltype(hit(t))>; };
      static_assert(!C<E>);
  1 [after-stop] 7/7 7/7 E/E E/E E/E 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { { t } -> Is<typename T::nope>; hit(t); };
      static_assert(!C<E>);
  2 [after-stop] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (requires { T::nope; hit(t); }); T::nope; };
      static_assert(!C<E>);
  3 [after-stop] all 7/7
      struct S { template <class T> explicit(requires (T t) { T::nope; hit(t); }) S(T) { } };
      S s = E{};
  4 [after-stop] all E/E
      template <class T> struct S { S(...); }; template <class T> requires (!requires (T t) { T::nope; hit(t); }) S(T) -> S<T>;
      S s(E{});
  5 [after-stop 2-level] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U> S(T, U) requires (!C<T, U>) { } };
      S s(E{}, 1);
  6 [after-stop 2-level] all 7/7
      template <class T> struct S { template <class U> S(T, U) requires (!requires { typename U::nope; hit(T{}); }) { } };
      S s(E{}, 1);
  7 [after-stop friend] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) friend int fr(S, U) { return 0; } };
      int z = fr(S<E>{}, 1);
  8 [after-stop friend] all 7/7
      template <class T> struct S { template <class U>  friend int fr(S, U) requires (!requires { typename U::nope; hit(T{}); }) { return 0; } };
      int z = fr(S<E>{}, 1);
  9 [after-stop friend] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U> requires (!C<T, U>) friend int fr(S, U) { return 0; } };
      int z = fr(S<E>{}, 1);
 10 [after-stop friend] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U>  friend int fr(S, U) requires (!C<T, U>) { return 0; } };
      int z = fr(S<E>{}, 1);
 11 [after-stop friend] all 7/7
      template <class U, class T> concept C = !requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <C<T> U> friend int fr(S, U) { return 0; } };
      int z = fr(S<E>{}, 1);
 12 [after-stop friend] all 7/7
      template <class U, class T> concept C = !requires { typename U::nope; hit(T{}); };
      template <class T> struct S { friend int fr(S, C<T> auto) { return 0; } };
      int z = fr(S<E>{}, 1);
 13 [after-stop friend] E/E E/E 7/50 E/E E/E E/E E/E
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) friend int fr(S, U); };
      int z = sizeof(fr(S<E>{}, 1));
 14 [after-stop friend] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) friend int fr(S, U) { return 0; } };
      S<E> s;
 15 [after-stop friend] all 7/7
      template <class T> struct S { friend int fr(S, int) requires (!requires (T t) { T::nope; hit(t); }) { return 0; } };
      int z = fr(S<E>{}, 1);
 16 [after-stop friend] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) friend struct FC; };
      S<E> s;
 17 [after-stop friend] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class U> concept H = requires { typename U::nope; };
      template <class T> struct S { template <class U> requires (!requires { requires H<U>; hit(T{}); }) friend int fr(S, U) { return 0; } };
      int z = fr(S<E>{}, 1);
 18 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 0; } };
      int z = S<E>{}.f(1);
 19 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> int f(U) requires (!requires { typename U::nope; hit(T{}); }) { return 0; } };
      int z = S<E>{}.f(1);
 20 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U); };
      template <class T> template <class U> requires (!requires { typename U::nope; hit(T{}); }) int S<T>::f(U) { return 0; }
      int z = S<E>{}.f(1);
 21 [after-stop member template] 7/50 7/50 E/E 7/50 E/50 E/E E/E
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U); };
      template <> template <class U> requires (!requires { typename U::nope; hit(E{}); }) int S<E>::f(U) { return 0; }
int z = S<E>{}.f(1);
 22 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U); };
      template <> template <> int S<E>::f<int>(int) { return 0; }
int z = S<E>{}.f(1);
 23 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 0; } };
      template struct S<E>;
template int S<E>::f<int>(int);
 24 [after-stop member template] 7/50 7/50 7/7 7/7 7/50 7/7 7/7
      template <class T> struct B0 { template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 0; } }; template <class T> struct S : B0<T> { using B0<T>::f; template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 1; } };
      int z = S<E>{}.f(1);
 25 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> int f(U) { return 1; } template <class U> requires (!requires { typename U::nope; hit(T{}); }) int f(U) { return 0; } };
      int z = S<E>{}.f(1);
 26 [after-stop member template] 7/7 E/E 7/7 7/7 7/7 7/7 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) struct D; };
      template <class T> template <class U> requires (!requires { typename U::nope; hit(T{}); }) struct S<T>::D { };
      S<E>::D<int> d;
 27 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) static constexpr int v = 0; };
      int z = S<E>::v<int>;
 28 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) operator U() { return 0; } };
      int z = S<E>{};
 29 [after-stop member template] all 7/7
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) S(U) { } };
      S<E> s(1);
 30 [after-stop member template] all 7/7
      template <template <class U> requires true class TT> struct H { };
      template <class T> struct S { template <class U> requires (!requires { typename U::nope; hit(T{}); }) struct D { }; };
      S<E>::D<int> d;
 31 [after-stop inside a concept] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = !([]<class U>(U) { return requires { typename U::nope; hit(T{}); }; }(1));
      static_assert(C<E>);
 32 [after-stop inside a concept] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = []<class U>(U) { if constexpr (requires { typename U::nope; hit(T{}); }) return 1; else return 0; }(1) == 0;
      static_assert(C<E>);
 33 [after-stop inside a concept] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires { requires []<class U>(U) { return !requires { typename U::nope; hit(T{}); }; }(1); };
      static_assert(C<E>);
 34 [after-stop inside a concept] all 7/7
      template <class T> concept C = []<class U>(U) requires (!requires { typename U::nope; hit(T{}); }) { return true; }(1);
      static_assert(C<E>);
 35 [after-stop inside a concept] all 7/7
      template <class T> concept C = []() { return !requires { typename T::nope; hit(T{}); }; }();
      static_assert(C<E>);
 36 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> concept CC = !C<T, int>;
      static_assert(CC<E>);
 37 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> concept CC = C<T, int> && true;
      static_assert(!CC<E>);
 38 [after-stop inside a concept] all E/E
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class... T> concept CC = !C<T...>;
      static_assert(CC<E, int>);
 39 [after-stop inside a concept] all 7/7
      template <class... T> concept C = requires (T... t) { (hit(typename T::nope{}), ...); (hit(t), ...); };
      static_assert(!C<E, int>);
 40 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct L { template <class U> static constexpr bool v = !C<T, U>; };
      static_assert(L<E>::v<int>);
 41 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct L { template <class U> using P = B<C<T, Box<U> *>>; };
      static_assert(sizeof(L<E>::P<int>) == 1);
 42 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> struct S { template <class U> friend int fr(S, U) requires (!C<T, U>) { return 0; } };
      int z = fr(S<E>{}, 1);
 43 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> int f() { auto l = [](auto u) { return C<T, decltype(u)>; }; return l(1); }
      int z = f<E>();
 44 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> concept D1 = !C<T, int>; template <class T> concept D2 = D1<T> && true;
      template <D1 T> int f(T) { return 0; } template <D2 T> int f(T) { return 1; }
      int z = f(E{});
 45 [after-stop inside a concept] all 7/7
      template <class T, class U> concept C = requires { typename U::nope; hit(T{}); };
      template <class T> concept D1 = !C<T, int>;
      template <class T> D1 auto f(T t) { return t; }
      auto z = f(E{});
 46 [after-stop inside a concept] all 7/7
      template <class T> concept C = requires { []<class U>(U) requires (!requires { typename U::nope; hit(T{}); }) { }(1); };
      static_assert(C<E>);
 47 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (b, T::nope) + b; };
      static_assert(!C<E>);
 48 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope + b + b; };
      static_assert(!C<E>);
 49 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b + b + T::nope; };
      static_assert(!C<E>);
 50 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope + b == b; };
      static_assert(!C<E>);
 51 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { -(T::nope + b); };
      static_assert(!C<E>);
 52 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { *b.nope; };
      static_assert(!C<E>);
 53 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b.nope + b; };
      static_assert(!C<E>);
 54 [operand-failed] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == b.nope; };
      static_assert(!C<E>);
 55 [operand-failed] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (T::nope == b) || (b == b); };
      static_assert(!C<E>);
 56 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope <=> b; };
      static_assert(!C<E>);
 57 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b = b = T::nope; };
      static_assert(!C<E>);
 58 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b[T::nope] + b; };
      static_assert(!C<E>);
 59 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope[b][b]; };
      static_assert(!C<E>);
 60 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (b ->* T::nope); };
      static_assert(!C<E>);
 61 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope->*b; };
      static_assert(!C<E>);
 62 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &(T::nope + b); };
      static_assert(!C<E>);
 63 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b += T::nope + b; };
      static_assert(!C<E>);
 64 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { !(b == T::nope); };
      static_assert(!C<E>);
 65 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope(b) + b; };
      static_assert(!C<E>);
 66 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b + T::nope(b); };
      static_assert(!C<E>);
 67 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { hit(T::nope) + b; };
      static_assert(!C<E>);
 68 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b + typename T::nope{}; };
      static_assert(!C<E>);
 69 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope{} + b; };
      static_assert(!C<E>);
 70 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (typename T::nope)b + b; };
      static_assert(!C<E>);
 71 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b + (typename T::nope)b; };
      static_assert(!C<E>);
 72 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(typename T::nope) + b; };
      static_assert(!C<E>);
 73 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b << sizeof(typename T::nope); };
      static_assert(!C<E>);
 74 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b + static_cast<typename T::nope>(b); };
      static_assert(!C<E>);
 75 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b + new typename T::nope(b); };
      static_assert(!C<E>);
 76 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new typename T::nope{b}; };
      static_assert(!C<E>);
 77 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new typename T::nope[3]; };
      static_assert(!C<E>);
 78 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new typename T::nope*(0); };
      static_assert(!C<E>);
 79 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new typename T::nope; };
      static_assert(!C<E>);
 80 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { delete T::nope(b); };
      static_assert(!C<E>);
 81 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { delete[] T::nope; };
      static_assert(!C<E>);
 82 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope.f(b); };
      static_assert(!C<E>);
 83 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope->f(b); };
      static_assert(!C<E>);
 84 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (*T::nope).f(b); };
      static_assert(!C<E>);
 85 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope.template f<T>(b); };
      static_assert(!C<E>);
 86 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope.~T(); };
      static_assert(!C<E>);
 87 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope->operator+(b); };
      static_assert(!C<E>);
 88 [operand-failed] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b.T::nope::f(b); };
      static_assert(!C<E>);
 89 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (b.*T::nope)(b); };
      static_assert(!C<E>);
 90 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (b.*T::nope); };
      static_assert(!C<E>);
 91 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b->*&T::nope; };
      static_assert(!C<E>);
 92 [operand-failed] all 7/7
      template <class... T> concept C = requires (Box<T> &... b) { (... + (T::nope + b)); };
      static_assert(!C<E>);
 93 [operand-failed] all 7/7
      template <class... T> concept C = requires (Box<T> &... b) { (... + (b + T::nope)); };
      static_assert(!C<E, E>);
 94 [operand-failed] all 7/7
      template <class T, class... U> concept C = requires (Box<U> &... b) { (T::nope + ... + b); };
      static_assert(!C<E, E, E>);
 95 [operand-failed] all 7/7
      template <class T, class... U> concept C = requires (Box<U> &... b) { (b + ... + T::nope); };
      static_assert(!C<E, E, E>);
 96 [operand-failed] all 7/7
      template <class T, class... U> concept C = requires (Box<U> &... b) { (T::nope == ... == b); };
      static_assert(!C<E, E>);
 97 [operand-failed] all 7/7
      template <class T, class... U> concept C = requires (Box<U> &... b) { (T::nope , ... , b); };
      static_assert(!C<E, E>);
 98 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope && b; };
      static_assert(!C<E>);
 99 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope || b; };
      static_assert(!C<E>);
100 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b || T::nope; };
      static_assert(!C<E>);
101 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope , b; };
      static_assert(!C<E>);
102 [operand-failed] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b , T::nope; };
      static_assert(!C<E>);
103 [operand-failed type] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope::template Q<Box<T>>; };
      static_assert(!C<E>);
104 [operand-failed type] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename Box<typename T::nope>::type; };
      static_assert(!C<E>);
105 [operand-failed type] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope::x::y; };
      static_assert(!C<E>);
106 [operand-failed qualifier] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope::x; };
      static_assert(!C<E>);
107 [operand-failed qualifier] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope::x + b; };
      static_assert(!C<E>);
108 [operand-failed qualifier] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::template Q<Box<T>>::x; };
      static_assert(!C<E>);
109 [operand-failed qualifier] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope{} . f(b); };
      static_assert(!C<E>);
110 [failed plain atom] all 7/7
      template <class T> concept C = bool(T::nope + dv<Box<T> &>());
      static_assert(!C<E>);
111 [failed plain atom] all 7/7
      template <class T> concept C = bool(dv<Box<T> &>() + T::nope);
      static_assert(!C<E>);
112 [failed plain atom] all 7/7
      template <class T> concept C = (dv<Box<T> &>() == T::nope);
      static_assert(!C<E>);
113 [failed plain atom] all 7/7
      template <class T> concept C = (T::nope == dv<Box<T> &>());
      static_assert(!C<E>);
114 [failed plain atom] all 7/7
      template <class T> concept C = (!T::nope);
      static_assert(!C<E>);
115 [failed plain atom] all 7/7
      template <class T> concept C = (sizeof(-T::nope) == 4);
      static_assert(!C<E>);
116 [failed plain atom] all 7/7
      template <class T> concept C = (sizeof(dv<Box<T> &>()[T::nope]) == 4);
      static_assert(!C<E>);
117 [failed plain atom] all 7/7
      template <class T> requires (sizeof(T::nope + dv<Box<T> &>()) == 4) int f(T); int f(...);
      static_assert(sizeof(f(E{})) == 4);
118 [failed plain atom friend] all 7/7
      template <class T> struct S { template <class U> requires (!(sizeof(U::nope + dv<Box<T> &>()) == 4)) friend int fr(S, U) { return 0; } friend int fr(S, long) { return 1; } };
      int z = fr(S<E>{}, 1);
119 [failed plain atom friend] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> struct S { template <class U> requires (sizeof(U::nope + hit(T{})) == 4) friend int fr(S, U) { return 0; } friend int fr(S, long) { return 1; } };
      int z = fr(S<E>{}, 1);
```

### B.3 Round 3: 195 forms

Header of every program of this round:

```cpp
struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int hit(...);
namespace acme {
int hit(const K<int> &);
int hit(const K<int> &, const K<int> &);
int operator+(const K<int> &, const K<int> &);
int operator==(const K<int> &, const K<int> &);
int operator<<(const K<int> &, const K<int> &);
int operator&&(const K<int> &, const K<int> &);
int operator,(const K<int> &, const K<int> &);
int operator->*(const K<int> &, const K<int> &);
int operator+=(const K<int> &, const K<int> &);
int operator!(const K<int> &);
}
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); int operator[](int); int operator+(int); Box(int); };
template <bool> struct B { };
template <class T> T dv();
template <int, class T> int hitt(T &);
template <class T, class U> concept Is = true;
template <class T, class U, class V> concept Is3 = true;
template <class T, class U> struct Two { using type = int; };

struct Del { Del() = delete; }; struct NoCopy { NoCopy(); NoCopy(const NoCopy &) = delete; }; struct Abs { virtual void a() = 0; };
template <class T> int del(T) = delete; template <class T> int two(T, int, long = 0); template <class T> int two(T, long, int = 0);
template <class T> requires (sizeof(T) > 1000) int con(T); template <class T> auto noret(T t) -> decltype(t.none());
struct Inc; struct Expl { explicit Expl(int); }; template <class T> struct Priv { int pub; private: int p; static int sp; using ty = int; int pf(); Priv(int, int); ~Priv(); };
template <class T> struct Prot { protected: int p; }; template <class T> struct Val { static constexpr int neg = -1, zero = 0; const int c = 1; int m; int bf : 3; int cf(); int &r; };
template <int N> struct Num { static constexpr int v = 1; }; extern int nonconst0; template <class T> constexpr int bad(T) { return nonconst0; }
template <class T> struct Conv { operator int() const; operator long() const; }; template <class T> struct Fin final { };
template <class T, class U> struct PickS { using type = U; }; template <class T, class U> using Pick = typename PickS<T, U>::type; int nonconst = 1;
```

```
  0 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { del(t); hit(t); };
      static_assert(!C<E>);
  1 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { del(t) + b; };
      static_assert(!C<E>);
  2 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == del(t); };
      static_assert(!C<E>);
  3 [X; hit(t);] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { (sizeof(T), Del{}); hit(t); };
      static_assert(!C<E>);
  4 [X + b;] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { (sizeof(T), Del{}) + b; };
      static_assert(!C<E>);
  5 [b == X;] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { b == (sizeof(T), Del{}); };
      static_assert(!C<E>);
  6 [X; hit(t);] all E/E
      template <class T> concept C = requires (T t, Box<T> &b) { two(t, 1); hit(t); };
      static_assert(!C<E>);
  7 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { two(t, 1) + b; };
      static_assert(!C<E>);
  8 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == two(t, 1); };
      static_assert(!C<E>);
  9 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { con(t); hit(t); };
      static_assert(!C<E>);
 10 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { con(t) + b; };
      static_assert(!C<E>);
 11 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == con(t); };
      static_assert(!C<E>);
 12 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { noret(t); hit(t); };
      static_assert(!C<E>);
 13 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { noret(t) + b; };
      static_assert(!C<E>);
 14 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == noret(t); };
      static_assert(!C<E>);
 15 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> &>().p; hit(t); };
      static_assert(!C<E>);
 16 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> &>().p + b; };
      static_assert(!C<E>);
 17 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Priv<T> &>().p; };
      static_assert(!C<E>);
 18 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>::sp; hit(t); };
      static_assert(!C<E>);
 19 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>::sp + b; };
      static_assert(!C<E>);
 20 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == Priv<T>::sp; };
      static_assert(!C<E>);
 21 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> &>().pf(); hit(t); };
      static_assert(!C<E>);
 22 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> &>().pf() + b; };
      static_assert(!C<E>);
 23 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Priv<T> &>().pf(); };
      static_assert(!C<E>);
 24 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>(1, 2); hit(t); };
      static_assert(!C<E>);
 25 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>(1, 2) + b; };
      static_assert(!C<E>);
 26 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Priv<T>(1, 2); };
      static_assert(!C<E>);
 27 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> *>()->~Priv(); hit(t); };
      static_assert(!C<E>);
 28 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> *>()->~Priv() + b; };
      static_assert(!C<E>);
 29 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Priv<T> *>()->~Priv(); };
      static_assert(!C<E>);
 30 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename Priv<T>::ty{}; hit(t); };
      static_assert(!C<E>);
 31 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { typename Priv<T>::ty{} + b; };
      static_assert(!C<E>);
 32 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == typename Priv<T>::ty{}; };
      static_assert(!C<E>);
 33 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Prot<T> &>().p; hit(t); };
      static_assert(!C<E>);
 34 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Prot<T> &>().p + b; };
      static_assert(!C<E>);
 35 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Prot<T> &>().p; };
      static_assert(!C<E>);
 36 [X; hit(t);] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { *(static_cast<void>(sizeof(T)), (void *)dv<T *>()); hit(t); };
      static_assert(!C<E>);
 37 [X + b;] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { *(static_cast<void>(sizeof(T)), (void *)dv<T *>()) + b; };
      static_assert(!C<E>);
 38 [b == X;] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { b == *(static_cast<void>(sizeof(T)), (void *)dv<T *>()); };
      static_assert(!C<E>);
 39 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, Inc>); hit(t); };
      static_assert(!C<E>);
 40 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, Inc>) + b; };
      static_assert(!C<E>);
 41 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(Pick<T, Inc>); };
      static_assert(!C<E>);
 42 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, void>); hit(t); };
      static_assert(!C<E>);
 43 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, void>) + b; };
      static_assert(!C<E>);
 44 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(Pick<T, void>); };
      static_assert(!C<E>);
 45 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, int()>); hit(t); };
      static_assert(!C<E>);
 46 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, int()>) + b; };
      static_assert(!C<E>);
 47 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(Pick<T, int()>); };
      static_assert(!C<E>);
 48 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(dv<Val<T> &>().bf); hit(t); };
      static_assert(!C<E>);
 49 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(dv<Val<T> &>().bf) + b; };
      static_assert(!C<E>);
 50 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(dv<Val<T> &>().bf); };
      static_assert(!C<E>);
 51 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { int{Pick<T, double>(3.5)}; hit(t); };
      static_assert(!C<E>);
 52 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { int{Pick<T, double>(3.5)} + b; };
      static_assert(!C<E>);
 53 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == int{Pick<T, double>(3.5)}; };
      static_assert(!C<E>);
 54 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { char{Num<sizeof(T) + 999>::v + 999}; hit(t); };
      static_assert(!C<E>);
 55 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { char{Num<sizeof(T) + 999>::v + 999} + b; };
      static_assert(!C<E>);
 56 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == char{Num<sizeof(T) + 999>::v + 999}; };
      static_assert(!C<E>);
 57 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &Pick<T, int>(3); hit(t); };
      static_assert(!C<E>);
 58 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &Pick<T, int>(3) + b; };
      static_assert(!C<E>);
 59 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == &Pick<T, int>(3); };
      static_assert(!C<E>);
 60 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &dv<Val<T> &>().bf; hit(t); };
      static_assert(!C<E>);
 61 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &dv<Val<T> &>().bf + b; };
      static_assert(!C<E>);
 62 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == &dv<Val<T> &>().bf; };
      static_assert(!C<E>);
 63 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<Val<T> &>().c = 1); hit(t); };
      static_assert(!C<E>);
 64 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<Val<T> &>().c = 1) + b; };
      static_assert(!C<E>);
 65 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (dv<Val<T> &>().c = 1); };
      static_assert(!C<E>);
 66 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ++dv<const Pick<T, int> &>(); hit(t); };
      static_assert(!C<E>);
 67 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ++dv<const Pick<T, int> &>() + b; };
      static_assert(!C<E>);
 68 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == ++dv<const Pick<T, int> &>(); };
      static_assert(!C<E>);
 69 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<const Val<T> &>().cf(); hit(t); };
      static_assert(!C<E>);
 70 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<const Val<T> &>().cf() + b; };
      static_assert(!C<E>);
 71 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<const Val<T> &>().cf(); };
      static_assert(!C<E>);
 72 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Val<T>::neg]); hit(t); };
      static_assert(!C<E>);
 73 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Val<T>::neg]) + b; };
      static_assert(!C<E>);
 74 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(int[Val<T>::neg]); };
      static_assert(!C<E>);
 75 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Val<T>::zero]); hit(t); };
      static_assert(!C<E>);
 76 [X + b;] 7/7 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Val<T>::zero]) + b; };
      static_assert(!C<E>);
 77 [b == X;] 7/7 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(int[Val<T>::zero]); };
      static_assert(!C<E>);
 78 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, void>[3]); hit(t); };
      static_assert(!C<E>);
 79 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, void>[3]) + b; };
      static_assert(!C<E>);
 80 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(Pick<T, void>[3]); };
      static_assert(!C<E>);
 81 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, int &>[3]); hit(t); };
      static_assert(!C<E>);
 82 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, int &>[3]) + b; };
      static_assert(!C<E>);
 83 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(Pick<T, int &>[3]); };
      static_assert(!C<E>);
 84 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Pick<T, int &> *>(); hit(t); };
      static_assert(!C<E>);
 85 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Pick<T, int &> *>() + b; };
      static_assert(!C<E>);
 86 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Pick<T, int &> *>(); };
      static_assert(!C<E>);
 87 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<1 / Val<T>::zero>::v; hit(t); };
      static_assert(!C<E>);
 88 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<1 / Val<T>::zero>::v + b; };
      static_assert(!C<E>);
 89 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Num<1 / Val<T>::zero>::v; };
      static_assert(!C<E>);
 90 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<bad(T{})>::v; hit(t); };
      static_assert(!C<E>);
 91 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<bad(T{})>::v + b; };
      static_assert(!C<E>);
 92 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Num<bad(T{})>::v; };
      static_assert(!C<E>);
 93 [X; hit(t);] 7/7 7/7 E/E E/E 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<sizeof(T) * nonconst>::v; hit(t); };
      static_assert(!C<E>);
 94 [X + b;] 7/7 7/7 E/E E/E 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<sizeof(T) * nonconst>::v + b; };
      static_assert(!C<E>);
 95 [b == X;] 7/7 7/7 E/E E/E 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Num<sizeof(T) * nonconst>::v; };
      static_assert(!C<E>);
 96 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T{1, 2, 3}; hit(t); };
      static_assert(!C<E>);
 97 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T{1, 2, 3} + b; };
      static_assert(!C<E>);
 98 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == T{1, 2, 3}; };
      static_assert(!C<E>);
 99 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<int>(t); hit(t); };
      static_assert(!C<E>);
100 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<int>(t) + b; };
      static_assert(!C<E>);
101 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == static_cast<int>(t); };
      static_assert(!C<E>);
102 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, Expl>{}; hit(t); };
      static_assert(!C<E>);
103 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, Expl>{} + b; };
      static_assert(!C<E>);
104 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, Expl>{}; };
      static_assert(!C<E>);
105 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](Expl) { return 1; }(Pick<T, int>(1)); hit(t); };
      static_assert(!C<E>);
106 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](Expl) { return 1; }(Pick<T, int>(1)) + b; };
      static_assert(!C<E>);
107 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == [](Expl) { return 1; }(Pick<T, int>(1)); };
      static_assert(!C<E>);
108 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dynamic_cast<Pick<T, int> *>(&t); hit(t); };
      static_assert(!C<E>);
109 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dynamic_cast<Pick<T, int> *>(&t) + b; };
      static_assert(!C<E>);
110 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dynamic_cast<Pick<T, int> *>(&t); };
      static_assert(!C<E>);
111 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<NoCopy *>(&t); hit(t); };
      static_assert(!C<E>);
112 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<NoCopy *>(&t) + b; };
      static_assert(!C<E>);
113 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == static_cast<NoCopy *>(&t); };
      static_assert(!C<E>);
114 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { const_cast<Pick<T, int> &>(1L); hit(t); };
      static_assert(!C<E>);
115 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { const_cast<Pick<T, int> &>(1L) + b; };
      static_assert(!C<E>);
116 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == const_cast<Pick<T, int> &>(1L); };
      static_assert(!C<E>);
117 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { reinterpret_cast<T *>(1.5); hit(t); };
      static_assert(!C<E>);
118 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { reinterpret_cast<T *>(1.5) + b; };
      static_assert(!C<E>);
119 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == reinterpret_cast<T *>(1.5); };
      static_assert(!C<E>);
120 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, Abs>{}; hit(t); };
      static_assert(!C<E>);
121 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, Abs>{} + b; };
      static_assert(!C<E>);
122 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, Abs>{}; };
      static_assert(!C<E>);
123 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { NoCopy(dv<Pick<T, NoCopy> &>()); hit(t); };
      static_assert(!C<E>);
124 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { NoCopy(dv<Pick<T, NoCopy> &>()) + b; };
      static_assert(!C<E>);
125 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == NoCopy(dv<Pick<T, NoCopy> &>()); };
      static_assert(!C<E>);
126 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Pick<T, Inc>; hit(t); };
      static_assert(!C<E>);
127 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Pick<T, Inc> + b; };
      static_assert(!C<E>);
128 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == new Pick<T, Inc>; };
      static_assert(!C<E>);
129 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (delete t, 1); hit(t); };
      static_assert(!C<E>);
130 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (delete t, 1) + b; };
      static_assert(!C<E>);
131 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (delete t, 1); };
      static_assert(!C<E>);
132 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { two(t); hit(t); };
      static_assert(!C<E>);
133 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { two(t) + b; };
      static_assert(!C<E>);
134 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == two(t); };
      static_assert(!C<E>);
135 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Val<T> &>().cf(t); hit(t); };
      static_assert(!C<E>);
136 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Val<T> &>().cf(t) + b; };
      static_assert(!C<E>);
137 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Val<T> &>().cf(t); };
      static_assert(!C<E>);
138 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Val<T>::neg(1); hit(t); };
      static_assert(!C<E>);
139 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Val<T>::neg(1) + b; };
      static_assert(!C<E>);
140 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Val<T>::neg(1); };
      static_assert(!C<E>);
141 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { -t; hit(t); };
      static_assert(!C<E>);
142 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { -t + b; };
      static_assert(!C<E>);
143 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == -t; };
      static_assert(!C<E>);
144 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, int>(1).x; hit(t); };
      static_assert(!C<E>);
145 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, int>(1).x + b; };
      static_assert(!C<E>);
146 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, int>(1).x; };
      static_assert(!C<E>);
147 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t->x; hit(t); };
      static_assert(!C<E>);
148 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t->x + b; };
      static_assert(!C<E>);
149 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == t->x; };
      static_assert(!C<E>);
150 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, int>(1)[2]; hit(t); };
      static_assert(!C<E>);
151 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, int>(1)[2] + b; };
      static_assert(!C<E>);
152 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, int>(1)[2]; };
      static_assert(!C<E>);
153 [X; hit(t);] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (Conv<T>{} + 1); hit(t); };
      static_assert(!C<E>);
154 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (Conv<T>{} + 1) + b; };
      static_assert(!C<E>);
155 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == (Conv<T>{} + 1); };
      static_assert(!C<E>);
156 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (true ? t : dv<NoCopy &>()); hit(t); };
      static_assert(!C<E>);
157 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (true ? t : dv<NoCopy &>()) + b; };
      static_assert(!C<E>);
158 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (true ? t : dv<NoCopy &>()); };
      static_assert(!C<E>);
159 [X; hit(t);] all E/E
      template <class T> concept C = requires (T t, Box<T> &b) { (throw t); hit(t); };
      static_assert(!C<E>);
160 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (throw t) + b; };
      static_assert(!C<E>);
161 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == (throw t); };
      static_assert(!C<E>);
162 [X; hit(t);] all E/E
      template <class T> concept C = requires (T t, Box<T> &b) { Val<T>::m; hit(t); };
      static_assert(!C<E>);
163 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Val<T>::m + b; };
      static_assert(!C<E>);
164 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == Val<T>::m; };
      static_assert(!C<E>);
165 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { noexcept(t.none()); hit(t); };
      static_assert(!C<E>);
166 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { noexcept(t.none()) + b; };
      static_assert(!C<E>);
167 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == noexcept(t.none()); };
      static_assert(!C<E>);
168 [X; hit(t);] 7/7 7/7 E/E E/E E/E 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { alignof(Pick<T, int()>); hit(t); };
      static_assert(!C<E>);
169 [X + b;] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { alignof(Pick<T, int()>) + b; };
      static_assert(!C<E>);
170 [b == X;] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == alignof(Pick<T, int()>); };
      static_assert(!C<E>);
171 [X; hit(t);] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { int(nullptr) + sizeof(T); hit(t); };
      static_assert(!C<E>);
172 [X + b;] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { int(nullptr) + sizeof(T) + b; };
      static_assert(!C<E>);
173 [b == X;] E/E E/E 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { b == int(nullptr) + sizeof(T); };
      static_assert(!C<E>);
174 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, Expl>(1).none; hit(t); };
      static_assert(!C<E>);
175 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, Expl>(1).none + b; };
      static_assert(!C<E>);
176 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, Expl>(1).none; };
      static_assert(!C<E>);
177 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (T)1; hit(t); };
      static_assert(!C<E>);
178 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (T)1 + b; };
      static_assert(!C<E>);
179 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (T)1; };
      static_assert(!C<E>);
180 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](Pick<T, int> &) { return 1; }(1); hit(t); };
      static_assert(!C<E>);
181 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](Pick<T, int> &) { return 1; }(1) + b; };
      static_assert(!C<E>);
182 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == [](Pick<T, int> &) { return 1; }(1); };
      static_assert(!C<E>);
183 [X; hit(t);] 7/7 7/7 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { (int)(static_cast<void>(sizeof(T))); hit(t); };
      static_assert(!C<E>);
184 [X + b;] 7/7 7/7 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { (int)(static_cast<void>(sizeof(T))) + b; };
      static_assert(!C<E>);
185 [b == X;] 7/7 7/7 7/7 7/7 7/7 E/E E/E
      template <class T> concept C = requires (T t, Box<T> &b) { b == (int)(static_cast<void>(sizeof(T))); };
      static_assert(!C<E>);
186 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ((T *)nullptr == (NoCopy *)nullptr); hit(t); };
      static_assert(!C<E>);
187 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ((T *)nullptr == (NoCopy *)nullptr) + b; };
      static_assert(!C<E>);
188 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == ((T *)nullptr == (NoCopy *)nullptr); };
      static_assert(!C<E>);
189 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<(1 << Val<T>::neg)>::v; hit(t); };
      static_assert(!C<E>);
190 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<(1 << Val<T>::neg)>::v + b; };
      static_assert(!C<E>);
191 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Num<(1 << Val<T>::neg)>::v; };
      static_assert(!C<E>);
192 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Num<2147483647 + sizeof(T) * 0 - Val<T>::neg>::v; hit(t); };
      static_assert(!C<E>);
193 [X + b;] 7/7 7/7 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Num<2147483647 + sizeof(T) * 0 - Val<T>::neg>::v + b; };
      static_assert(!C<E>);
194 [b == X;] 7/7 7/7 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == Num<2147483647 + sizeof(T) * 0 - Val<T>::neg>::v; };
      static_assert(!C<E>);
```

### B.4 Round 4: 192 forms

Header of every program of this round:

```cpp
struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
int hit(...);
namespace acme {
int hit(const K<int> &);
int hit(const K<int> &, const K<int> &);
int operator+(const K<int> &, const K<int> &);
int operator==(const K<int> &, const K<int> &);
int operator<<(const K<int> &, const K<int> &);
int operator&&(const K<int> &, const K<int> &);
int operator,(const K<int> &, const K<int> &);
int operator->*(const K<int> &, const K<int> &);
int operator+=(const K<int> &, const K<int> &);
int operator!(const K<int> &);
}
template <class T> struct Box { using type = decltype(hit(T{})); int f(int); int operator()(int); int operator[](int); int operator+(int); Box(int); };
template <bool> struct B { };
template <class T> T dv();
template <int, class T> int hitt(T &);
template <class T, class U> concept Is = true;
template <class T, class U, class V> concept Is3 = true;
template <class T, class U> struct Two { using type = int; };

struct Del { Del() = delete; }; struct NoCopy { NoCopy(); NoCopy(const NoCopy &) = delete; }; struct Abs { virtual void a() = 0; };
template <class T> int del(T) = delete; template <class T> int two(T, int, long = 0); template <class T> int two(T, long, int = 0); int amb(int, long); int amb(long, int);
template <class T> requires (sizeof(T) > 1000) int con(T); template <class T> auto noret(T t) -> decltype(t.none());
struct Inc; struct Expl { explicit Expl(int); }; template <class T> struct Priv { int pub; private: int p; static int sp; using ty = int; int pf(); Priv(int, int); ~Priv(); };
template <class T> struct Prot { protected: int p; }; template <class T> struct Val { static constexpr int neg = -1, zero = 0; const int c = 1; int m; int bf : 3; int cf(); int &r; };
template <int N> struct Num { static constexpr int v = 1; }; extern int nonconst0; template <class T> constexpr int bad(T) { return nonconst0; }
template <class T> struct Conv { operator int() const; operator long() const; }; template <class T> struct Fin final { };

template <class T, class U> struct PickS { using type = U; }; template <class T, class U> using Pick = typename PickS<T, U>::type; int nonconst = 1;
struct L1 { int m; void g(); static int s; enum { en }; }; struct L2 { int m; void g(); static int s; enum { en }; }; template <class T> struct Amb : L1, L2 { };
template <class T> struct Rel { bool operator==(const Rel &); bool operator!=(const Rel &) = delete; operator int(); }; template <class T> struct AOp { };
template <class T> int operator-(AOp<T>, long); template <class T> int operator-(AOp<T>, unsigned); template <class T> int operator*(AOp<T>, int) = delete;
template <class T> requires (sizeof(T) > 1000) int operator/(AOp<T>, int); template <class T> struct AB { AB(T); }; int ab(AB<int>); int ab2(AB<long>); int ab2(AB<int>);
template <class T> struct Mem { template <class U> static int mt(U *); static int ov(int *); static int ov(long *); private: static int pr(int *); public: static int del(int) = delete; int nsm(int); template <class U> requires (sizeof(U) > 100) static int mc(U); };
template <class T, int N = 0> int nt(T, char (*)[N] = 0); template <class T> int lst(T, T); template <class... A> int dflt(A..., int); enum class SE { a };
```

```
  0 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { amb(Pick<T, int>(1), 1); hit(t); };
      constexpr bool value = C<E>;
  1 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { amb(Pick<T, int>(1), 1) + b; };
      constexpr bool value = C<E>;
  2 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == amb(Pick<T, int>(1), 1); };
      constexpr bool value = C<E>;
  3 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Amb<T> &>().m; hit(t); };
      constexpr bool value = C<E>;
  4 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Amb<T> &>().m + b; };
      constexpr bool value = C<E>;
  5 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Amb<T> &>().m; };
      constexpr bool value = C<E>;
  6 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Amb<T>::s; hit(t); };
      constexpr bool value = C<E>;
  7 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Amb<T>::s + b; };
      constexpr bool value = C<E>;
  8 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Amb<T>::s; };
      constexpr bool value = C<E>;
  9 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Amb<T>::en; hit(t); };
      constexpr bool value = C<E>;
 10 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Amb<T>::en + b; };
      constexpr bool value = C<E>;
 11 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Amb<T>::en; };
      constexpr bool value = C<E>;
 12 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Amb<T> &>().g(); hit(t); };
      constexpr bool value = C<E>;
 13 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Amb<T> &>().g() + b; };
      constexpr bool value = C<E>;
 14 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Amb<T> &>().g(); };
      constexpr bool value = C<E>;
 15 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} - 1); hit(t); };
      constexpr bool value = C<E>;
 16 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} - 1) + b; };
      constexpr bool value = C<E>;
 17 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (AOp<T>{} - 1); };
      constexpr bool value = C<E>;
 18 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} * 1); hit(t); };
      constexpr bool value = C<E>;
 19 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} * 1) + b; };
      constexpr bool value = C<E>;
 20 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (AOp<T>{} * 1); };
      constexpr bool value = C<E>;
 21 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} / 1); hit(t); };
      constexpr bool value = C<E>;
 22 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} / 1) + b; };
      constexpr bool value = C<E>;
 23 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (AOp<T>{} / 1); };
      constexpr bool value = C<E>;
 24 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} % 1); hit(t); };
      constexpr bool value = C<E>;
 25 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (AOp<T>{} % 1) + b; };
      constexpr bool value = C<E>;
 26 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (AOp<T>{} % 1); };
      constexpr bool value = C<E>;
 27 [X; hit(t);] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<Rel<T> &>() != dv<Rel<T> &>()); hit(t); };
      constexpr bool value = C<E>;
 28 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<Rel<T> &>() != dv<Rel<T> &>()) + b; };
      constexpr bool value = C<E>;
 29 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == (dv<Rel<T> &>() != dv<Rel<T> &>()); };
      constexpr bool value = C<E>;
 30 [X; hit(t);] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<const Rel<T> &>() == dv<Rel<T> &>()); hit(t); };
      constexpr bool value = C<E>;
 31 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<const Rel<T> &>() == dv<Rel<T> &>()) + b; };
      constexpr bool value = C<E>;
 32 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == (dv<const Rel<T> &>() == dv<Rel<T> &>()); };
      constexpr bool value = C<E>;
 33 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::mt(t); hit(t); };
      constexpr bool value = C<E>;
 34 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::mt(t) + b; };
      constexpr bool value = C<E>;
 35 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::mt(t); };
      constexpr bool value = C<E>;
 36 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::ov(t); hit(t); };
      constexpr bool value = C<E>;
 37 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::ov(t) + b; };
      constexpr bool value = C<E>;
 38 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::ov(t); };
      constexpr bool value = C<E>;
 39 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::ov(nullptr); hit(t); };
      constexpr bool value = C<E>;
 40 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::ov(nullptr) + b; };
      constexpr bool value = C<E>;
 41 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::ov(nullptr); };
      constexpr bool value = C<E>;
 42 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::pr(t); hit(t); };
      constexpr bool value = C<E>;
 43 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::pr(t) + b; };
      constexpr bool value = C<E>;
 44 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::pr(t); };
      constexpr bool value = C<E>;
 45 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::pr(nullptr); hit(t); };
      constexpr bool value = C<E>;
 46 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::pr(nullptr) + b; };
      constexpr bool value = C<E>;
 47 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::pr(nullptr); };
      constexpr bool value = C<E>;
 48 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::del(1); hit(t); };
      constexpr bool value = C<E>;
 49 [X + b;] 7/7 7/7 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::del(1) + b; };
      constexpr bool value = C<E>;
 50 [b == X;] 7/7 7/7 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::del(1); };
      constexpr bool value = C<E>;
 51 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::nsm(1); hit(t); };
      constexpr bool value = C<E>;
 52 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::nsm(1) + b; };
      constexpr bool value = C<E>;
 53 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::nsm(1); };
      constexpr bool value = C<E>;
 54 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::mc(t); hit(t); };
      constexpr bool value = C<E>;
 55 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Mem<T>::mc(t) + b; };
      constexpr bool value = C<E>;
 56 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Mem<T>::mc(t); };
      constexpr bool value = C<E>;
 57 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ab(t); hit(t); };
      constexpr bool value = C<E>;
 58 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ab(t) + b; };
      constexpr bool value = C<E>;
 59 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == ab(t); };
      constexpr bool value = C<E>;
 60 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ab2(t); hit(t); };
      constexpr bool value = C<E>;
 61 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ab2(t) + b; };
      constexpr bool value = C<E>;
 62 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == ab2(t); };
      constexpr bool value = C<E>;
 63 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { nt(t, 1); hit(t); };
      constexpr bool value = C<E>;
 64 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { nt(t, 1) + b; };
      constexpr bool value = C<E>;
 65 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == nt(t, 1); };
      constexpr bool value = C<E>;
 66 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { lst(t, 1); hit(t); };
      constexpr bool value = C<E>;
 67 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { lst(t, 1) + b; };
      constexpr bool value = C<E>;
 68 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == lst(t, 1); };
      constexpr bool value = C<E>;
 69 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope{}; hit(t); };
      constexpr bool value = C<E>;
 70 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::nope{} + b; };
      constexpr bool value = C<E>;
 71 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == typename T::nope{}; };
      constexpr bool value = C<E>;
 72 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::template nope<int>{}; hit(t); };
      constexpr bool value = C<E>;
 73 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename T::template nope<int>{} + b; };
      constexpr bool value = C<E>;
 74 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == typename T::template nope<int>{}; };
      constexpr bool value = C<E>;
 75 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope; hit(t); };
      constexpr bool value = C<E>;
 76 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope + b; };
      constexpr bool value = C<E>;
 77 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == T::nope; };
      constexpr bool value = C<E>;
 78 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t.nope; hit(t); };
      constexpr bool value = C<E>;
 79 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t.nope + b; };
      constexpr bool value = C<E>;
 80 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == t.nope; };
      constexpr bool value = C<E>;
 81 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (&t)->nope; hit(t); };
      constexpr bool value = C<E>;
 82 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (&t)->nope + b; };
      constexpr bool value = C<E>;
 83 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (&t)->nope; };
      constexpr bool value = C<E>;
 84 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t.nope(); hit(t); };
      constexpr bool value = C<E>;
 85 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { t.nope() + b; };
      constexpr bool value = C<E>;
 86 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == t.nope(); };
      constexpr bool value = C<E>;
 87 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope::x; hit(t); };
      constexpr bool value = C<E>;
 88 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T::nope::x + b; };
      constexpr bool value = C<E>;
 89 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == T::nope::x; };
      constexpr bool value = C<E>;
 90 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Pick<T, Inc> &>().x; hit(t); };
      constexpr bool value = C<E>;
 91 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Pick<T, Inc> &>().x + b; };
      constexpr bool value = C<E>;
 92 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Pick<T, Inc> &>().x; };
      constexpr bool value = C<E>;
 93 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>::ty; hit(t); };
      constexpr bool value = C<E>;
 94 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>::ty + b; };
      constexpr bool value = C<E>;
 95 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Priv<T>::ty; };
      constexpr bool value = C<E>;
 96 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, int>::x; hit(t); };
      constexpr bool value = C<E>;
 97 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, int>::x + b; };
      constexpr bool value = C<E>;
 98 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, int>::x; };
      constexpr bool value = C<E>;
 99 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, SE>::b; hit(t); };
      constexpr bool value = C<E>;
100 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, SE>::b + b; };
      constexpr bool value = C<E>;
101 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, SE>::b; };
      constexpr bool value = C<E>;
102 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, SE>(0).x; hit(t); };
      constexpr bool value = C<E>;
103 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Pick<T, SE>(0).x + b; };
      constexpr bool value = C<E>;
104 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Pick<T, SE>(0).x; };
      constexpr bool value = C<E>;
105 [X; hit(t);] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (void)sizeof(T); hit(t); };
      constexpr bool value = C<E>;
106 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { (void)sizeof(T) + b; };
      constexpr bool value = C<E>;
107 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == (void)sizeof(T); };
      constexpr bool value = C<E>;
108 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { del(t); hit(t); };
      constexpr bool value = C<E>;
109 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { del(t) + b; };
      constexpr bool value = C<E>;
110 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == del(t); };
      constexpr bool value = C<E>;
111 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (sizeof(T), Pick<T, Del>{}); hit(t); };
      constexpr bool value = C<E>;
112 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (sizeof(T), Pick<T, Del>{}) + b; };
      constexpr bool value = C<E>;
113 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (sizeof(T), Pick<T, Del>{}); };
      constexpr bool value = C<E>;
114 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> *>()->~Priv(); hit(t); };
      constexpr bool value = C<E>;
115 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Priv<T> *>()->~Priv() + b; };
      constexpr bool value = C<E>;
116 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Priv<T> *>()->~Priv(); };
      constexpr bool value = C<E>;
117 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>(1, 2); hit(t); };
      constexpr bool value = C<E>;
118 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { Priv<T>(1, 2) + b; };
      constexpr bool value = C<E>;
119 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == Priv<T>(1, 2); };
      constexpr bool value = C<E>;
120 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Val<T>::zero]); hit(t); };
      constexpr bool value = C<E>;
121 [X + b;] 7/7 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Val<T>::zero]) + b; };
      constexpr bool value = C<E>;
122 [b == X;] 7/7 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(int[Val<T>::zero]); };
      constexpr bool value = C<E>;
123 [X; hit(t);] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { alignof(Pick<T, int()>); hit(t); };
      constexpr bool value = C<E>;
124 [X + b;] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { alignof(Pick<T, int()>) + b; };
      constexpr bool value = C<E>;
125 [b == X;] 7/7 7/7 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == alignof(Pick<T, int()>); };
      constexpr bool value = C<E>;
126 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, int()>); hit(t); };
      constexpr bool value = C<E>;
127 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(Pick<T, int()>) + b; };
      constexpr bool value = C<E>;
128 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(Pick<T, int()>); };
      constexpr bool value = C<E>;
129 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { alignof(Pick<T, Inc>); hit(t); };
      constexpr bool value = C<E>;
130 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { alignof(Pick<T, Inc>) + b; };
      constexpr bool value = C<E>;
131 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == alignof(Pick<T, Inc>); };
      constexpr bool value = C<E>;
132 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<Pick<T, void> *>() + 1); hit(t); };
      constexpr bool value = C<E>;
133 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<Pick<T, void> *>() + 1) + b; };
      constexpr bool value = C<E>;
134 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (dv<Pick<T, void> *>() + 1); };
      constexpr bool value = C<E>;
135 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { *dv<Pick<T, void> *>(); hit(t); };
      constexpr bool value = C<E>;
136 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { *dv<Pick<T, void> *>() + b; };
      constexpr bool value = C<E>;
137 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == *dv<Pick<T, void> *>(); };
      constexpr bool value = C<E>;
138 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { char{Pick<T, int>(300)}; hit(t); };
      constexpr bool value = C<E>;
139 [X + b;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { char{Pick<T, int>(300)} + b; };
      constexpr bool value = C<E>;
140 [b == X;] 7/50 7/50 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == char{Pick<T, int>(300)}; };
      constexpr bool value = C<E>;
141 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (Pick<T, int *>)1.5; hit(t); };
      constexpr bool value = C<E>;
142 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (Pick<T, int *>)1.5 + b; };
      constexpr bool value = C<E>;
143 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (Pick<T, int *>)1.5; };
      constexpr bool value = C<E>;
144 [X; hit(t);] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Pick<T, int>(1)]); hit(t); };
      constexpr bool value = C<E>;
145 [X + b;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { sizeof(int[Pick<T, int>(1)]) + b; };
      constexpr bool value = C<E>;
146 [b == X;] all 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == sizeof(int[Pick<T, int>(1)]); };
      constexpr bool value = C<E>;
147 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](char *) { return 1; }((sizeof(T), "x")); hit(t); };
      constexpr bool value = C<E>;
148 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](char *) { return 1; }((sizeof(T), "x")) + b; };
      constexpr bool value = C<E>;
149 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == [](char *) { return 1; }((sizeof(T), "x")); };
      constexpr bool value = C<E>;
150 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ((long &)Pick<T, int>(1)); hit(t); };
      constexpr bool value = C<E>;
151 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { ((long &)Pick<T, int>(1)) + b; };
      constexpr bool value = C<E>;
152 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == ((long &)Pick<T, int>(1)); };
      constexpr bool value = C<E>;
153 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<T *>() == Pick<T, int>(1)); hit(t); };
      constexpr bool value = C<E>;
154 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<T *>() == Pick<T, int>(1)) + b; };
      constexpr bool value = C<E>;
155 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (dv<T *>() == Pick<T, int>(1)); };
      constexpr bool value = C<E>;
156 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<T *>() == dv<Pick<T, SE> *>()); hit(t); };
      constexpr bool value = C<E>;
157 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (dv<T *>() == dv<Pick<T, SE> *>()) + b; };
      constexpr bool value = C<E>;
158 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (dv<T *>() == dv<Pick<T, SE> *>()); };
      constexpr bool value = C<E>;
159 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (true ? (void)0 : t); hit(t); };
      constexpr bool value = C<E>;
160 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { (true ? (void)0 : t) + b; };
      constexpr bool value = C<E>;
161 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == (true ? (void)0 : t); };
      constexpr bool value = C<E>;
162 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &T{}; hit(t); };
      constexpr bool value = C<E>;
163 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { &T{} + b; };
      constexpr bool value = C<E>;
164 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == &T{}; };
      constexpr bool value = C<E>;
165 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<T &>()(); hit(t); };
      constexpr bool value = C<E>;
166 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<T &>()() + b; };
      constexpr bool value = C<E>;
167 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<T &>()(); };
      constexpr bool value = C<E>;
168 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<Pick<T, int> *>(dv<const Pick<T, int> *>()); hit(t); };
      constexpr bool value = C<E>;
169 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { static_cast<Pick<T, int> *>(dv<const Pick<T, int> *>()) + b; };
      constexpr bool value = C<E>;
170 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == static_cast<Pick<T, int> *>(dv<const Pick<T, int> *>()); };
      constexpr bool value = C<E>;
171 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Pick<T, int &> *>(); hit(t); };
      constexpr bool value = C<E>;
172 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { dv<Pick<T, int &> *>() + b; };
      constexpr bool value = C<E>;
173 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == dv<Pick<T, int &> *>(); };
      constexpr bool value = C<E>;
174 [X; hit(t);] 7/50 7/50 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new int[Val<T>::neg]; hit(t); };
      constexpr bool value = C<E>;
175 [X + b;] 7/50 7/50 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new int[Val<T>::neg] + b; };
      constexpr bool value = C<E>;
176 [b == X;] 7/50 7/50 7/50 7/50 7/50 7/7 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == new int[Val<T>::neg]; };
      constexpr bool value = C<E>;
177 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Pick<T, int()>; hit(t); };
      constexpr bool value = C<E>;
178 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { new Pick<T, int()> + b; };
      constexpr bool value = C<E>;
179 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == new Pick<T, int()>; };
      constexpr bool value = C<E>;
180 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename Val<T>::neg{}; hit(t); };
      constexpr bool value = C<E>;
181 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { typename Val<T>::neg{} + b; };
      constexpr bool value = C<E>;
182 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == typename Val<T>::neg{}; };
      constexpr bool value = C<E>;
183 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](Expl) { return 1; }({Pick<T, int>(1)}); hit(t); };
      constexpr bool value = C<E>;
184 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { [](Expl) { return 1; }({Pick<T, int>(1)}) + b; };
      constexpr bool value = C<E>;
185 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == [](Expl) { return 1; }({Pick<T, int>(1)}); };
      constexpr bool value = C<E>;
186 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T{.nope = 1}; hit(t); };
      constexpr bool value = C<E>;
187 [X + b;] 7/7 7/7 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { T{.nope = 1} + b; };
      constexpr bool value = C<E>;
188 [b == X;] 7/7 7/7 7/7 7/7 7/7 7/50 7/50
      template <class T> concept C = requires (T t, Box<T> &b) { b == T{.nope = 1}; };
      constexpr bool value = C<E>;
189 [X; hit(t);] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T(1, 2); hit(t); };
      constexpr bool value = C<E>;
190 [X + b;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { T(1, 2) + b; };
      constexpr bool value = C<E>;
191 [b == X;] all 7/7
      template <class T> concept C = requires (T t, Box<T> &b) { b == T(1, 2); };
      constexpr bool value = C<E>;
```

