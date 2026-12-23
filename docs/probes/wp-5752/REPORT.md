# WP-5752: when six C++ compilers complete a class for argument-dependent lookup, and when they substitute a skipped operand

A measured report for a tooling client. No product code was changed.

How to read it:

- **(run)**: programs showed it. **(read)**: my reading of the C++ draft; all quotations of the standard are avoided, and section numbers and contents are from memory unless a sentence says otherwise.
- "g++" means g++ 13, 14 and 16.1; "clang" means clang 19 and 22; "kiln 19" and "kiln 22" are one kiln build with `-fclang-compat=19` and `=22`.
- **yes**: the event was observed. **no**: it was not observed, and a twin program in the same place, in which it must happen, does show it. **E**: the program is rejected for another reason. **X**: the compiler crashed. **-**: not available (g++ 13 has no C++26).
- `K<X>` is the class whose completion is observed. `No<T>` is a false concept, `Yes<T>` a true one, and `Hit<T>` is `sizeof(K<T>) > 0`. The complete preludes are in appendix A.
- Two witnesses, always in separate programs: a friend function that `K` defines, which makes `flag(Tag{})` a constant from then on, and a `static_assert` inside `K` that fails when `K<X>` is instantiated.

Size: 8804 programs, 191964 compiler runs. No run timed out; 263 runs ended in an internal compiler error, all in g++ and all in one form (section 5.3).

## 1. The two claims

**Claim 1: "An operand that is skipped as a whole in the normal form (parentheses allowed, no fold, no concept-id argument that only the skipped part uses, dependent content) is not substituted by g++ 13, 14, 16.1 or clang 19, 22, in C++20 and C++26, at -O0 and with -O2 -Wall -Wextra." Refuted as worded. It is confirmed for satisfaction checks.**

- *For satisfaction checks* (run): 672 programs, 12736 runs of g++ and clang: 12736 no. The 452 twins in which the operand must be evaluated: 8588 yes. In C++26 this covers g++ 14, 16.1 and clang only, because g++ 13 has no C++26.
- *Where it fails* (run): the clause is written out on a member, friend or template template parameter of a class template, the skipped operand names the parameter of that ENCLOSING template, and the enclosing template is instantiated. Four places: friend templates (g++), template template parameters (g++), a using-declaration beside a member of the same signature (g++ 16.1, clang), and an inherited constructor template beside a constructor template of the same signature (clang). Section 5.3 has the list.

**Claim 2: "A discarded statement in an instantiated template whose condition is no longer dependent is not substituted", same compilers, standards and flags. Confirmed** (run): 215 programs, 3981 runs of g++ and clang: 3981 no. The 127 twins with a kept statement: 2365 yes. kiln gives the same answers. The claim needs "names a template parameter": what does not depend on one is checked when the template is defined (section 5.2).

## 2. The rule behind claim 1

What matters is **who substitutes** (the cases are run, the wording of the rule is mine):

1. **The satisfaction check.** A compiler asks whether constraints are satisfied, with the template's own arguments: overload resolution, choice of a partial specialization, a template-id, a concept-id. It walks the normal form from left to right. An operand that `&&` or `||` skips is not touched. No exception in g++ or clang for operands skipped as a whole.
2. **The instantiation of the enclosing class.** Some compilers put the arguments of the enclosing template into the clause of a member, a friend or a template template parameter, before anybody asks whether it is satisfied. There is no left to right then: every part that names the enclosing parameter is substituted, in both operands. g++ completes classes that a plain expression needs (`sizeof`, a static member, a requires-expression, an argument `typename K<T>::type`), but does not evaluate a concept-id or a variable template. clang evaluates concept-ids too; clang 22 does not instantiate the variable template.
3. **The definition of the template.** Parts that name no template parameter at all may be checked at once, skipped or not. Whether a class is completed then depends on how it is used; the table "At the definition or when tried" below has the exception for g++.

**The rule without a list of places.** A skipped operand is completed by none of g++ 13, 14, 16.1 and clang 19, 22 if all four conditions hold (run: no row of this report contradicts it; it is tested, not proved):

- a. `&&` or `||` of the normal form skips it as a whole. It is not an element of a fold and does not stand below another operator (`!`, a cast, `==`, `?:`).
- b. Everything in it that could complete a class depends on a template parameter.
- c. What is asked about does not stand in an argument of a concept-id, unless that whole concept-id is skipped.
- d. It stands inside a concept definition, or it depends on no parameter of an enclosing template, not even through a member of the enclosing class.

For kiln one more: it does not stand in a nested requirement (defect 1).

Behind (d): operands that depend only on the parameters of the constrained template itself, 180 programs in 9 places, among them all four that fail above, 4860 runs in all seven: 4860 no. Operands inside a concept, `requires Cn<U, T>`: 248 programs, 5640 runs in all seven: 5640 no. A second author attacked this pair of cases with 66 further programs (6 places, 11 forms of the clause, C++20) and found no counter-example; they are not in the counts here, and their controls do not fire for template template parameters.

Why each condition is needed; every line is a counter-example to the rule without it:

| form | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | programs | text (read) |
|---|---|---|---|---|---|---|---|---|---|---|
| a: fold inside a concept, C++20, `C = ((sizeof(Ts) != 99 && sizeof(K<Ts>) > 0) && ...)` | C++20 | yes | yes | yes | yes | yes | yes | yes | 6 | see 5.1 |
| a: fold inside a concept, C++20, `C = ((sizeof(Ts) != 99 && sizeof(K<Ts>) > 0) && ...)` | C++26 | - | yes | yes | no | no | yes | yes | 6 | see 5.1 |
| a: below another operator, `(!(No<T> && sizeof(K<T>) > 0))` | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 4 | see 5.1 |
| b: a part without a parameter, `C = No<T> && (sizeof(T) + sizeof(K<X>) > 0)`, C only defined | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 12 | [temp.res.general] |
| b: the same with `bool(sizeof(T) == 0 \|\| Hit<X>)` | C++20, C++26 | no | no | no | yes | yes | yes | yes | 4 | [temp.res.general] |
| b, control: every part names T, `sizeof(T) + sizeof(K<T>) > 0` | C++20, C++26 | no | no | no | no | no | no | no | 12 |  |
| c: argument inside a concept, `D2<T, U> = No<T> && Any<U>`, `C<T> = D2<T, typename K<T>::type>` | C++20, C++26 | no | no | no | yes | yes | yes | yes | 2 | see 5.1 |
| d: friend function template, `sizeof(Z) > 0` with the member `using Z = K<T>;`, or `sizeof(*pk) > 0` with `static K<T> *pk;` | C++20, C++26 | yes | yes | yes | no | no | no | no | 8 | [temp.inst] |
| d: using-declaration, `sizeof(Z) > 0`, `Hit<TT>` with `using TT = T;` | C++20, C++26 | no | no | 8 no + 8 yes | yes | yes | no | no | 8 | open, see below |
| d: inherited constructor template, all three members | C++20, C++26 | no | no | no | yes | yes | no | no | 12 | open, see below |

**At the definition or when tried** (run, C++20, 150 programs, both witnesses). `K<X>` depends on no parameter, so condition (b) is not met. When it is completed depends on the USE. The three g++ versions agree in every cell, and so do the clangs and both kiln levels:

| question | form | `sizeof(K<X>)` | `K<X>{}` | `K<X>()` | `call that returns K<X>` | pointer arithmetic | `noexcept(K<X>())` | null pointer only |
|---|---|---|---|---|---|---|---|---|
| completed at the definition | function, beside a dependent part, only declared | yes | yes | g++ no, clang and kiln yes | g++ no, clang and kiln yes | g++ no, clang and kiln yes | g++ no, clang and kiln yes | no |
| completed at the definition | function, whole operand of decltype, only declared | yes | yes | yes | no | yes | yes | no |
| completed at the definition | concept, whole atom without a parameter, only defined | yes | yes | yes | yes | g++ no, clang and kiln yes | g++ no, clang and kiln yes | no |
| completed at the definition | concept, beside sizeof(T) without a comma, skipped | yes | yes | - | yes | g++ no, clang and kiln yes | g++ no, clang and kiln yes | no |
| when tried | function, beside a dependent part, tried | yes | yes | yes | yes | yes | yes | no |
| when tried | concept, whole atom without a parameter, evaluated | yes | yes | yes | yes | g++ no, clang and kiln yes | g++ no, clang and kiln yes | no |
| when tried | concept, beside sizeof(T) without a comma, evaluated | yes | yes | - | yes | yes | yes | no |

- *At the definition, in all seven:* `sizeof(K<X>)` and `K<X>{}`. A second author measured more uses with the `static_assert` witness (C++20, 17 uses in a concept and in a trailing return type): also at the definition in all seven are `K<int>::v`, `K<int>::type`, `static_cast<K<int>>(1)`, `new K<int>`, a conversion to `const K<int> &`, member access, and argument-dependent lookup or an operator on a `K<int>`. I read those programs but did not run them.
- *At the definition in clang and kiln, in g++ only when the template is tried:* `K<X>()`, a call that returns `K<X>` by value, pointer arithmetic and `noexcept(K<X>())`, if they stand beside a dependent part of the same expression. The second author found the same for `K<int>(1)`. If nothing in the expression depends on a parameter, g++ completes `K<X>()` at the definition too. It does the same for pointer arithmetic and `noexcept` in `decltype(...)`; but in an atom of a concept that has no parameter at all it never completes the class for these two, not even when the atom is evaluated. `sizeof` of the call needs the size, so it completes at the definition in all seven.
- *Never:* a pointer that is only formed, and `decltype(call)` with a call that returns `K<X>` by value ([dcl.type.decltype]). The bare type as return or parameter type belongs here too (second author). One trap (run): `(K<X> *)nullptr, T{}` completes `K<X>` in all seven when it is tried, because the comma is an operator with an operand of class type and its lookup looks into `K<X>`; with `sizeof(@) + sizeof(T)` it does not.

So in g++ a skipped operand with only the uses of the second group is not completed, although condition (b) is not met. Condition (b) stays as it is: it is a condition for "safe", and the exception holds for g++ only. "Tried" means here that the arguments are substituted into the declaration. Whether a candidate that is only found, and dropped before that, completes the class was not measured.

Condition (d) is cautious: of 54 places in which the clause itself holds an operand that depends on an enclosing parameter, 40 have no hit in any of the seven, 3 only in kiln, and 11 in g++ or clang. The constrained member template is one of the 40.

What the text says (read): the constraints of a member or friend are not instantiated together with the class. Substitution happens when satisfaction is determined, or when declarations are compared ([temp.inst], [temp.constr.decl]). By that text g++ is wrong for friend templates and template template parameters. For the comparison beside a using-declaration ([namespace.udecl]) the text leaves room.

## 3. The two questions

**(a) Is an associated class completed before its friends are looked for? Yes, in all seven, whenever `K<X>` is an associated class** (run). This holds for a pointer, a reference, a pointer to a pointer, `W<K<X>>`, `W<K<X> *>`, nested `W`, function types and pointers to members, evaluated or not, in a requires-expression, in a concept, and in an instantiated template; and the friend is then found. It does not happen when the call name is parenthesized or qualified, or when ordinary lookup finds a function object, a block-scope declaration or a class member. In a template that is only defined it does not happen for a dependent call, but it does for a call that does not depend on a parameter. `K<X>` can also be completed without argument-dependent lookup, by a conversion check in overload resolution (section 4.2).

**(b) Is a skipped operand or a discarded statement ever substituted? A discarded statement never; a skipped operand not in a satisfaction check, with the exceptions below** (run). Besides the places of section 5.3 there are five forms in which "skipped" does not hold:

1. an argument of a concept-id that only the skipped operand uses: clang and kiln substitute it, g++ does not;
2. folds: in C++20 all compilers substitute every element of a fold over plain operands, and clang and kiln every element of a fold over concept-ids;
3. `&&` and `||` below `!`, a cast, `==` or `?:`: this is one atomic constraint, and an ordinary expression;
4. parts that name no template parameter;
5. a generic lambda whose `if constexpr` condition still depends on the lambda's own parameter: clang and kiln.

**Parentheses alone do not make one atomic constraint** ([temp.constr.normal]): `(No<T> && Hit<T>)` is still a conjunction, in all seven (run: every clause of section 5.3 is written with parentheses).

**(c) `__and_fn` / `__or_fn` of libstdc++.** Safe in all seven (run): when `__enable_if_t<bool(B::value)>...` fails for one element, no later element is instantiated. Section 6.

## 4. Table (a): argument-dependent lookup

### 4.1 By type of the argument

Calls `call(dv<TYPE>())`; `dv<T>()` returns `T &` and completes nothing. Ordinary lookup finds one function that takes exactly this type, so that no conversion is needed. "ADL" is the plain call, "paren" is `(call)(…)`. Six contexts per cell: evaluated, unevaluated, requires-expression, requires-expression in a concept, instantiated template, and a call that does not depend on a parameter in a template that is only defined. "Friend found" is a further program whose result type tells whether the friend of `K<X>` was chosen. All 1186 programs of this section have the same answers in C++20 and in C++26 (g++ 13: C++20 only).

| type of the argument | question | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|---|
| object `K<X>`; enumeration nested in K&lt;X> `K<X>::E`; class nested in K&lt;X> `K<X>::N`; object of a class derived from K&lt;X> `DT<X>`; member template argument TT&lt;K&lt;X>::In> `TT<K<X>::template In>` | ADL | yes | yes | yes | yes | yes | yes | yes |
| | paren | yes | yes | yes | yes | yes | yes | yes |
| | friend found | yes | yes | yes | yes | yes | yes | yes |
| lvalue through a reference `K<X>`; pointer `K<X> *`; pointer to pointer `K<X> **`; `W<K<X>>`; pointer to W&lt;K&lt;X>> `W<K<X>> *`; `W<K<X> *>`; `W<W<K<X>>>`; `W<int, K<X>>`; `W<void (K<X>)>`; pointer to function, parameter `void (*)(K<X>)`; pointer to function, return type `K<X> (*)()`; function lvalue, parameter `void (K<X>)`; pointer to function, pointer parameter `void (*)(K<X> *)`; pointer to member of type K&lt;X> `K<X> O::*`; pointer to member function with parameter K&lt;X> `void (O::*)(K<X>)`; array of pointers `K<X> *[2]`; array of K&lt;X> `K<X>[2]`; pointer to a class derived from K&lt;X> `DT<X> *`; W&lt;derived from K&lt;X>> `W<DT<X>>` | ADL | yes | yes | yes | yes | yes | yes | yes |
| | paren | no | no | no | no | no | no | no |
| | friend found | yes | yes | yes | yes | yes | yes | yes |
| pointer to data member of K&lt;X> `int K<X>::*`; pointer to member function of K&lt;X> `void (K<X>::*)()` | ADL | yes | yes | yes | yes | yes | yes | yes |
| | paren | yes | yes | yes | no | no | no | no |
| | friend found | yes | yes | yes | yes | yes | yes | yes |
| template template argument TT&lt;K> `TT<K>`; unrelated type `O *` | ADL | no | no | no | no | no | no | no |
| | paren | no | no | no | no | no | no | no |
| non-type argument of type K&lt;X> * `NP<static_cast<K<X> *>(nullptr)>` | ADL | no | no | no | no | no | no | no |
| | paren | no | no | no | no | no | no | no |
| | friend found | no | no | no | no | no | no | no |

Notes:

- Types nested in `K<X>`, objects of a derived class and `K<X>` objects complete `K<X>` by necessity, as the "paren" lines show. They say nothing about argument-dependent lookup.
- g++ completes the class already when the type "pointer to member of `K<X>`" is formed, even in a template that is only defined. In that row g++ cannot tell the two events apart; clang and kiln can.
- `TT<K>` and a non-type argument `NP<(K<X> *)nullptr>` do not make `K<X>` an associated class ([basic.lookup.argdep]), and no compiler completes it.
- A dependent call in a template that is only defined: no completion in any compiler, for every type whose name does not need `K<X>`.

### 4.2 Other calls, and completion without argument-dependent lookup

| program | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| pointer, qualified call; pointer, ordinary lookup finds a function object; pointer, ordinary lookup finds a block-scope declaration; pointer, ordinary lookup finds a member function; pointer, ordinary lookup finds a function template, parenthesized; pointer, wrong number of parameters beside, parenthesized; `W<K<X>>`, qualified call; `W<K<X>>`, ordinary lookup finds a function object; `W<K<X>>`, ordinary lookup finds a block-scope declaration; `W<K<X>>`, ordinary lookup finds a member function; `W<K<X>>`, ordinary lookup finds a function template, parenthesized; `W<K<X>>`, wrong number of parameters beside, parenthesized; lvalue, qualified call; lvalue, ordinary lookup finds a function object; lvalue, ordinary lookup finds a block-scope declaration; lvalue, ordinary lookup finds a member function; lvalue, ordinary lookup finds a function template, parenthesized; lvalue, wrong number of parameters beside, parenthesized; pointer, only void *, parenthesized; lvalue, only const `K<X>` &, parenthesized; `W<K<X>>`, a candidate takes Bs, parenthesized; `W<K<X>>`, operator == called by name, parenthesized; pointers, built-in ==; pointer, built-in !; pointer, address of the lvalue, built-in &; range-based for over It<`K<X>`>, member begin; overload set as the argument, one takes `K<X>` *, parenthesized; template-id tf<`K<X>`> as the argument, parenthesized; new-expression with a placement pointer; `W<K<X>>` in a braced-init-list | no | no | no | no | no | no | no |
| pointer, ordinary lookup finds a function template; pointer, call with explicit template arguments; `W<K<X>>`, ordinary lookup finds a function template; `W<K<X>>`, call with explicit template arguments; lvalue, ordinary lookup finds a function template; lvalue, call with explicit template arguments; pointer, a candidate takes Bs *, parenthesized; pointer, only void *, ADL; pointer, only Bs * and void *, parenthesized; lvalue, a candidate takes Bs &, parenthesized; `W<K<X>>`, operator ==; `W<K<X>>`, unary operator !; range-based for over It<`K<X>`>, begin by argument-dependent lookup; overload set as the argument, one takes `K<X>` *; second argument is the pointer; call with too few arguments for every function; friend found for an overload set, one takes `K<X>` *; only the friend is declared, no other function of the name | yes | yes | yes | yes | yes | yes | yes |
| lvalue, only an ellipsis, parenthesized; template-id tf<`K<X>`> as the argument; template-id tf<`K<X>` *> as the argument; friend found for a template-id tf<`K<X>`> | yes | yes | yes | no | no | no | no |
| constant asked for: completed after the only question; constant asked for: asked before and after, no completion | no | no | no | no | no | no | no |
| constant asked for: completed before the only question | yes | yes | yes | yes | yes | yes | yes |
| constant asked for: asked before and after the completion, answer of the second | yes | yes | yes | no | no | yes | yes |

- A candidate that takes `Bs *` or `Bs &` completes `K<X>` in all seven, because the compiler must know the bases; `void *` and `const K<X> &` do not. Only g++ completes it for an ellipsis.
- `call(tf<K<X>>)`, a template-id as the argument: g++ completes `K<X>` and finds its friend; clang and kiln do not. By my reading of [basic.lookup.argdep] g++ is right.
- `__builtin_constant_p(flag(Tag{}))` asked before AND after the completion: clang repeats its first answer, g++ and kiln give the new one. Every other program in this report therefore asks once, at the end.

### 4.3 `K<X>` that cannot be completed

| definition of `K` | where the call stands | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|---|
| declared, never defined | evaluated | yes | yes | yes | yes | yes | yes | yes |
| declared, never defined | concept | yes | yes | yes | yes | yes | yes | yes |
| declared, never defined | overload with a fallback | yes | yes | yes | yes | yes | yes | yes |
| error in the base clause | evaluated | E | E | E | E | E | E | E |
| error in the base clause | concept | E | E | E | E | E | E | E |
| error in the base clause | overload with a fallback | E | E | E | E | E | E | E |
| error in a member | evaluated | E | E | E | E | E | E | E |
| error in a member | concept | E | E | E | E | E | E | E |
| error in a member | overload with a fallback | E | E | E | E | E | E | E |
| static_assert | evaluated | E | E | E | E | E | E | E |
| static_assert | concept | E | E | E | E | E | E | E |
| static_assert | overload with a fallback | E | E | E | E | E | E | E |
| ambiguous partial specializations | evaluated | E | E | E | E | E | E | E |
| ambiguous partial specializations | concept | E | E | E | no | no | no | no |
| ambiguous partial specializations | overload with a fallback | E | E | E | no | no | no | no |
| error in the signature of a friend | evaluated | E | E | E | E | E | E | E |
| error in the signature of a friend | concept | E | E | E | E | E | E | E |
| error in the signature of a friend | overload with a fallback | E | E | E | E | E | E | E |
| error in the body of a member function | evaluated | yes | yes | yes | yes | yes | yes | yes |
| error in the body of a member function | concept | yes | yes | yes | yes | yes | yes | yes |
| error in the body of a member function | overload with a fallback | yes | yes | yes | yes | yes | yes | yes |

"yes" means that the call is valid (or that the concept is true or the first overload was chosen), "E" is an error outside the immediate context, "no" is a substitution failure. Three argument types per cell: pointer, `W<K<X>>`, pointer to function. With a parenthesized name the 63 twins give: 819 yes.

So an incomplete class is ignored, and an error inside the class is a hard error in every compiler, also in a concept. The compilers differ only for ambiguous partial specializations.

## 5. Table (b): skipped operands and discarded statements

### 5.1 Constraints, satisfaction check

"yes" means that `K<X>` was completed from the operand that the operator skips. Every line has the same answers for the function, concept and other forms it covers; a mixed cell gives the counts.

| form | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | programs | text (read) |
|---|---|---|---|---|---|---|---|---|---|---|
| operand skipped as a whole: every place, 17 forms of the operand, every nesting | C++20, C++26 | no | no | no | no | no | no | no | 672 | not substituted: [temp.constr.op]/2 and /3 |
| the same inside a nested requirement, `requires { requires No<T> && Hit<T>; }` | C++20, C++26 | no | no | no | no | no | yes | yes | 12 | not substituted: a nested requirement checks satisfaction, [expr.prim.req.nested] |
| whole concept-id skipped, `No<T> && D5<T, typename K<T>::type>` | C++20, C++26 | no | no | no | no | no | no | no | 8 | as the first row |
| argument of a concept-id, used only by the operand that `&&` skips: `D2<T, typename K<T>::type>` with `D2 = No<T> && Any<U>` | C++20, C++26 | no | no | no | yes | yes | yes | yes | 22 | by my reading not substituted: an atom is substituted with its own parameter mapping, when it is checked, [temp.constr.atomic] |
| the same with `\|\|`: `D3 = Yes<T> \|\| Any<U>` | C++20, C++26 | no | no | no | yes | no | yes | yes | 10 | as the row above |
| the same, U in no atom: `D4 = Yes<T>` | C++20, C++26 | no | no | no | yes | no | yes | yes | 4 | as the row above |
| the argument is `K<T>` itself | C++20, C++26 | no | no | no | no | no | no | no | 4 | naming a class does not complete it, [temp.inst]/2 |
| fold over concept-ids, element after the deciding one: `(HS<Ts> && ...)`, also packs of type-constraints | C++20 | no | no | no | yes | yes | yes | yes | 52 | C++20: one atom, an ordinary fold; C++26: elements are checked in order and the rest is skipped (fold expanded constraint, P2963) |
| fold over concept-ids, element after the deciding one: `(HS<Ts> && ...)`, also packs of type-constraints | C++26 | - | no | no | no | no | yes | yes | 52 | C++20: one atom, an ordinary fold; C++26: elements are checked in order and the rest is skipped (fold expanded constraint, P2963) |
| fold over plain operands: `((sizeof(Ts) != 99 && sizeof(K<Ts>) > 0) && ...)` | C++20 | yes | yes | yes | yes | yes | yes | yes | 12 | as the row above. In C++26 clang follows it, g++ and kiln do not |
| fold over plain operands: `((sizeof(Ts) != 99 && sizeof(K<Ts>) > 0) && ...)` | C++26 | - | yes | yes | no | no | yes | yes | 12 | as the row above. In C++26 clang follows it, g++ and kiln do not |
| two folds, the second skipped as a whole: `(No<Ts> && ...) && (HS<Ts> && ...)` | C++20, C++26 | no | no | no | no | no | no | no | 8 | as the first row |
| negated fold, `!(HS<Ts> && ...)` | C++20, C++26 | no | no | no | yes | yes | yes | yes | 4 | one atom in C++20; in C++26 the text is open to me |
| `&&` or `\|\|` inside one atom, `!(No<T> && …)`, `bool(…)`, `(…) == true`, `(…) ? true : false`; right operand: concept-id | C++20, C++26 | no | no | no | yes | yes | yes | yes | 32 | one atom, substituted as a whole, [temp.constr.atomic]. The text does not say that a skipped concept-id or variable is evaluated |
| `&&` or `\|\|` inside one atom, `!(No<T> && …)`, `bool(…)`, `(…) == true`, `(…) ? true : false`; right operand: sizeof | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 32 | one atom, substituted as a whole, [temp.constr.atomic] |
| `&&` or `\|\|` inside one atom, `!(No<T> && …)`, `bool(…)`, `(…) == true`, `(…) ? true : false`; right operand: variable template | C++20, C++26 | no | no | no | yes | yes | yes | yes | 32 | one atom, substituted as a whole, [temp.constr.atomic]. The text does not say that a skipped concept-id or variable is evaluated |
| `&&` or `\|\|` inside one atom, `!(No<T> && …)`, `bool(…)`, `(…) == true`, `(…) ? true : false`; right operand: function call | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 32 | one atom, substituted as a whole, [temp.constr.atomic] |
| the same in `requires { requires bool(…); }`; right operand: concept-id | C++20, C++26 | no | no | no | yes | yes | yes | yes | 8 | as the row of the same operand above |
| the same in `requires { requires bool(…); }`; right operand: sizeof | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | as the row of the same operand above |
| the same in `requires { requires bool(…); }`; right operand: variable template | C++20, C++26 | no | no | no | yes | yes | yes | yes | 8 | as the row of the same operand above |
| the same in `requires { requires bool(…); }`; right operand: function call | C++20, C++26 | yes | yes | yes | yes | yes | no | no | 8 | as the row of the same operand above |
| the same in the body of a lambda called in the atom; right operand: concept-id | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary function body |
| the same in the body of a lambda called in the atom; right operand: sizeof | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary function body |
| the same in the body of a lambda called in the atom; right operand: variable template | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary function body |
| the same in the body of a lambda called in the atom; right operand: function call | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary function body |
| subsumption: two viable candidates compared (functions, partial specializations, members) | C++20, C++26 | no | no | no | no | no | no | no | 12 | atoms are compared, not evaluated, [temp.constr.order] |
| redeclaration or definition out of the class, then a call | C++20, C++26 | no | no | no | no | no | no | no | 12 | compared by equivalence, [temp.over.link] |
| error messages: failed `static_assert`, call without a fallback, placeholder, template-id; also `-fconcepts-diagnostics-depth=9` | C++20, C++26 | no | no | no | no | no | no | no | 49 | the notes replay no skipped operand |
| error messages for `!(Yes<T> \|\| Hit<T>)` | C++20, C++26 | no | no | no | yes | yes | yes | yes | 8 | one atom, as above |
| NOT dependent on a template parameter, skipped, the template is only declared: `sizeof(K<X>)`, `K<X>::v`, `K<X>::type` as an argument, requires-expression | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 90 | may be checked at the definition, [temp.res.general] |
| NOT dependent on a template parameter, skipped, the template is only declared: concept-id `Hit<X>` | C++20, C++26 | no | no | no | yes | yes | yes | yes | 18 | may be checked at the definition, [temp.res.general] |
| NOT dependent on a template parameter, skipped, the template is only declared: variable template `v<X>` | C++20, C++26 | no | no | no | no | no | yes | yes | 18 | may be checked at the definition, [temp.res.general] |

The same concept-ids in an ORDINARY expression (initializer of a variable template, condition of `if constexpr`, `static_assert`, template argument, …), where nothing is a constraint:

| form | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | programs | text (read) |
|---|---|---|---|---|---|---|---|---|---|---|
| No&lt;T> && uses U | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 16 | an ordinary expression; the argument is part of the template-id |
| Yes&lt;T> \|\| uses U | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary expression; the argument is part of the template-id |
| U in no atom | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary expression; the argument is part of the template-id |
| false && uses U | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary expression; the argument is part of the template-id |

### 5.2 Discarded statements

| form | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | programs | text (read) |
|---|---|---|---|---|---|---|---|---|---|---|
| discarded statement, condition dependent, false or in the `else` branch: 22 kinds of statement and 13 further shapes | C++20, C++26 | no | no | no | no | no | no | no | 215 | not instantiated: [stmt.if]/2 |
| `static_assert` in a discarded branch | C++20, C++26 | no | no | no | no | no | no | no | 9 | as above |
| NOT dependent on a parameter, `if constexpr (false)` or a dependent condition: `sizeof`, member type, `static_assert`, call, alias, argument-dependent call | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 42 | names that do not depend are checked at the definition, [temp.res.general] |
| the same: `K<X> k;`, a lambda or a local class that contains it | C++20 | 54 no + 18 yes | 36 no + 12 yes | 36 no + 12 yes | yes | yes | yes | yes | 24 | as above |
| the same: `K<X> k;`, a lambda or a local class that contains it | C++26 | - | 18 no + 6 yes | 18 no + 6 yes | yes | yes | yes | yes | 24 | as above |
| discarded statement outside a template | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 22 | an ordinary statement is checked in full, [stmt.if]/2 |
| generic lambda in a template, condition on the parameter of the lambda | C++20, C++26 | no | no | no | yes | yes | yes | yes | 24 | the condition still depends after the first instantiation, so the statement is not yet discarded, [stmt.if]/2 |
| generic lambda in a template, condition on the parameter of the template | C++20, C++26 | no | no | no | no | no | no | no | 12 | not instantiated |
| operands of the condition itself: `if constexpr (No<T> && Hit<T>)`, right operand sizeof, concept-id, variable | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 8 | an ordinary expression |
| init-statement of a discarded `if constexpr (K<T> k; No<T>)` | C++20, C++26 | yes | yes | yes | yes | yes | yes | yes | 2 | it is not a substatement |

A discarded `return` takes no part in the deduction of the return type (10 programs, in the counts above). Number of the next lambda in the mangled name, after a lambda in the part named here:

| where the earlier lambda stands | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| no lambda before | first | first | first | first | first | first | first |
| lambda before, kept | second | second | second | second | second | second | second |
| lambda before, plain statement | second | second | second | second | second | second | second |
| lambda before, discarded, dependent condition | first | first | first | first | first | first | first |
| lambda before, discarded, false | first | first | first | first | first | first | first |
| lambda before, discarded else | first | first | first | first | first | first | first |
| generic lambda before, discarded | first | first | first | first | first | first | first |
| lambda in the skipped part of a clause | first | first | first | first | first | first | first |
| lambda in the evaluated part of a clause | first | first | first | second | first | first | first |

A discarded lambda never takes a number, so it leaves no trace in the mangled name.

### 5.3 Places where a clause may be substituted without a satisfaction check

The clause is `(No<U> && right)` or `(Yes<U> || right)`; `right` names the parameter `T` of the enclosing template. Right operands: concept-id `Hit<T>`, `sizeof(K<T>) > 0`, `requires { typename K<T>::type; }`, static member `K<T>::v`, variable template, `Any<typename K<T>::type>`. "raw" = all of these except the concept-id and the variable template. "all but variable" = all except the variable template. Unless the line says "called" or "used", the member is never called: only the enclosing class is instantiated. The places come from [temp.friend], [temp.over.link], [namespace.udecl], [temp.expl.spec], [temp.class.order], [over.over], [temp.arg.template] and [temp.deduct.guide].

`\*`: no program exists in which this compiler evaluates the clause in this place, not even with an operand that is not skipped, so "no" means that the clause is not looked at. All other "no" cells have a firing twin.

| place | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| friend function template, clause after the template parameter list; friend function template, class only completed, never an object | raw | raw | raw | no | no | no | no |
| friend function template, declaration only | raw | raw | raw | E | E | E | E |
| friend class template | raw | raw | raw | no\* | no\* | all | all |
| using-declaration, member templates with clauses that differ; using-declaration, member function that is not a template | no | no | raw | all | all but variable | all | all |
| template template parameter of a member template; template template parameter, member alias template; template template parameter, class only instantiated | raw | raw | raw | no\* | no\* | no\* | no\* |
| nested class template defined out of the class | no | no | no | E | no | no | no |
| using-declaration, clause on the base member only; using-declaration, clause on the derived member only; using-declaration, base class not dependent | no | no | no | no | no | all | all |
| using-declaration, member templates, the same trailing clause in both | no | no | raw | all | all but variable | no | no |
| inherited constructor template | no | no | no | all | all but variable | no | no |
| friend function, not a template; member function, not a template; member template; member template, trailing clause; member class template; partial specialization of a member class template; member variable template; member alias template; generic lambda in a function template; generic lambda, leading clause; two member templates that differ in the clause, class instantiated; two member templates, both viable, called (comparison by subsumption); constructor template, implicit guide; member template defined out of the class, class instantiated; explicit instantiation of the class; explicit specialization of the class; member template of a member class; derived class, no using-declaration; conversion function template; local class with a generic lambda; explicit instantiation of a function template; explicit specialization of a function template; address of an overload set; two member functions that differ in the clause, class instantiated; friend declared by two classes; member function hidden by one of a derived class; copy constructor of a class template, used; defaulted special member; friend function template, trailing clause; friend function template, class only named; using-declaration, no member of the same signature; two partial specializations of a member class template; deduction guide of a member class template; member variable template, defined out of the class; generic lambda as a default member initializer; generic lambda as a default argument; constrained auto parameter of a member; constrained auto parameter of a member, called; type-constraint of a member template; type-constraint of a friend function template; friend with a constrained auto parameter; clause Cn&lt;U, T> of a friend function template; clause Cn&lt;U, T> and a using-declaration; type-constraints and a using-declaration; subsumption between member templates; explicit specialization of the only member template; explicit instantiation of the only member template | no | no | no | no | no | no | no |
| explicit specialization of a member template that has an overload without a clause; explicit instantiation of a member template that has an overload without a clause | no, or X | no, or X | no, or X | no | no | no | no |
| alias guide | no | no | no | not measured | not measured | no | no |
| template template parameter, member function template; clause Cn&lt;U, T> of a template template parameter; type-constraint in a template template parameter | no\* | no\* | no\* | no\* | no\* | no\* | no\* |

- Friend function template: g++ substitutes already when the enclosing class is completed by `sizeof`; not when it is only named, and not when the clause is trailing. The line "declaration only" is rejected by all but g++ 13, because a constrained friend template must be a definition ([temp.friend]).
- Using-declaration: kiln depends on whether the two clauses are the same (defect 8). clang does not.
- "no, or X": g++ stops with an internal compiler error (`push_access_scope`) when a member template is explicitly specialized or instantiated and an overload without a clause is also viable. This also happens without `K` in the clause. Without that overload: no substitution.
- Two member templates with a plain operand in both clauses are ambiguous in all seven when both are viable, because the two atoms are not identical. The skipped operand is not substituted then either.

## 6. `__and_fn` / `__or_fn`, and other ways to stop at the first failed element

One sentence: **the library form is safe in all seven; what is not safe is a comma fold in `decltype`, which clang 19 and 22 substitute from the last element.** (run) C++17, C++20 and C++26, and C++17 with `-O2 -Wall -Wextra`; packs of 1 to 17 elements; failure by a false value, by a missing member and by an incomplete class.

Pack expansions as a list: 501 programs, 14028 runs: 13160 no, 852 E, 16 yes. 378 must-fire twins: 10500 yes, 84 E.

Is an element after the failing one instantiated?

| form | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | programs |
|---|---|---|---|---|---|---|---|---|
| __and_fn (library text); __or_fn (library text); __and_ class; __or_ class; installed &lt;type_traits>, std::__and_; installed &lt;type_traits>, std::__or_; without the conversion bool(); typename enable_if<>::type instead of the alias; leading return type; default template argument; function parameter type; function parameter type, class template argument list; parameter list of a function type; class template argument list, return type; partial specialization; pack deduced, call without argument-dependent lookup; no fallback overload, void_t detection; two packs in one expansion; two expansions, the first fails | no | no | no | no | no | no | no | 24 each |
| installed &lt;type_traits>, std::conjunction; installed &lt;type_traits>, std::disjunction | 18 E + 54 no | 24 E + 72 no | 24 E + 72 no | 24 E + 72 no | 24 E + 72 no | 24 E + 72 no | 24 E + 72 no | 24 each |
| comma fold in decltype | no | no | no | yes | yes | no | no | 24 each |
| conjunction fold in one enable_if | 18 no + 54 yes | 24 no + 72 yes | 24 no + 72 yes | yes | yes | 24 no + 72 yes | 24 no + 72 yes | 24 each |
| pack of the enclosing class | E | E | E | 92 E + 4 yes | 92 E + 4 yes | E | E | 24 each |
| pack of the enclosing class, element dependent on both | 18 E + 54 no | 24 E + 72 no | 24 E + 72 no | 20 E + 72 no + 4 yes | 20 E + 72 no + 4 yes | 24 E + 72 no | 24 E + 72 no | 24 each |

- The library text is the same in the headers of g++ 13, 14 and 16, with `bool(_Bn::value)`. The lines "installed" use the header each compiler finds: every g++ its own, clang and kiln that of libstdc++ 14.
- `std::conjunction` and `std::disjunction` are ill-formed for an element without `value`; those are the E runs.
- "conjunction fold in one enable_if", `__enable_if_t<(bool(B::value) && ...)>`: for a false value every element is instantiated by all seven, because the whole condition is one expression. If an element has no `value`, g++ and kiln stop there, clang does not.
- "pack of the enclosing class": when the class template that owns the pack is instantiated, the failing element is an error of the class, not of the overload. Those programs are ill-formed in all seven. The element after it is not instantiated either, with one exception: if the failing element is an incomplete class, both clangs report the error and go on, and the later element is then instantiated (the 4 yes in each row). "Element dependent on both" is well-formed except for elements that are incomplete or have no `value`.
- A second set of 19 programs, written independently, gives the same answers (PROGRAMS.md, set k). In one of them, `member`, the pack belongs to an enclosing class and nothing depends on the member, so the program is E in all seven.
- In kiln (read in the source for WP-5745, not measured here): the expansion runs in one loop (`expand_pattern_impl`, `templ/pack.rs`). The caller says directly before whether it is a template argument list or a function parameter list. A fold goes through the same loop and is marked by its caller as a fold.
- The text (read): substitution proceeds in lexical order and stops at the first failure, [temp.deduct.general]/7. A comma fold has a lexical order too, so clang differs from the text there.

## 7. Differences between kiln and the other compilers

Each program is complete after the short prelude below; `seen` has 50 elements for yes and 7 for no. Each was run with both witnesses, except 10 and 11, where the question is whether the program is accepted. All answers are (run) at C++20 and C++26, -O0 and -O2 -Wall -Wextra. All verdicts are (read).

```cpp
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } using type = int; };
// ... the program ...
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];
```

### Defect 1. A nested requirement substitutes the skipped operand

```cpp
template <class T> concept No = false;
template <class T> concept C = requires { requires No<T> && (sizeof(K<T>) > 0); };
constexpr bool r = C<int>;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | no | no | yes | yes |

```cpp
template <class T> concept C = requires { requires (sizeof(T) > 0) || (sizeof(K<T>) > 0); };
constexpr bool r = C<int>;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | no | no | yes | yes |

**kiln is wrong**, alone. A nested requirement is satisfied or not like any other constraint: [expr.prim.req.nested], [temp.constr.op].

### Defect 2. C++26: a fold over concept-ids does not stop at the deciding element

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> concept E = (sizeof(T) == 1) || Hit<T>;
template <class... Ts> concept C = (E<Ts> || ...);
constexpr bool r = C<char, int>;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20 | no | no | no | yes | yes | yes | yes |
| C++26 | - | no | no | no | no | yes | yes |

**kiln is wrong in C++26**, alone: a fold expanded constraint checks its elements in order and skips the rest (P2963, [temp.constr.fold]). In C++20 the fold is one atom and kiln answers like clang.

### Defect 3. A constexpr function named in `requires bool(false && fn<T>())` is not instantiated

```cpp
template <class T> constexpr bool fn() { return sizeof(K<T>) > 0; }
template <class T> concept C = requires { requires bool(false && fn<T>()); };
constexpr bool r = C<int>;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | yes | yes | yes | yes | yes | no | no |

**kiln is wrong, by my reading**, alone. A function named by a potentially constant evaluated expression is needed for constant evaluation, even if the evaluation does not use it ([temp.inst], [expr.const]). With the same operand directly in an atom, or with a deduced return type, kiln does instantiate it.

### Defect 4. A variable template-id without a template parameter is instantiated when the template is declared

```cpp
template <class T> constexpr bool v = sizeof(K<T>) > 0;
template <class T> requires v<int> int f(T);
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | no | no | yes | yes |

**kiln differs from all others.** The clause is an unevaluated operand and is never checked here, so nothing asks for the variable: [temp.constr.atomic], [temp.res.general]. An early check is allowed by the text, but it makes a program fail that nobody else rejects.

### Defect 5. An argument that no evaluated atom uses: level 22 answers like clang 19

```cpp
template <class T, class U> concept A = true;
template <class T> concept C = A<T, typename K<T>::type>;
constexpr bool r = C<int>;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | no | yes | yes |

**Level 22 does not match clang 22.** By my reading nothing is substituted: an atom gets only its own parameter mapping, [temp.constr.atomic]. With `No<T> && Any<U>` instead of `true`, clang 22 also says yes and level 22 matches.

### Defect 6. A friend class template with a clause

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct M { template <class U> requires Hit<T> friend struct F; };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | no | no | yes | yes |

**kiln differs from all others** for a concept-id and a variable template. The constraints are not instantiated with the class: [temp.inst], [temp.friend]. For a plain expression g++ says yes too, clang no.

### Defect 7. A using-declaration beside a member when only one of the two has a clause

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
struct Ba { template <class U> int m(U); };
template <class T> struct M : Ba { using Ba::m; template <class U> requires Hit<T> int m(U); };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | no | no | yes | yes |

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct Ba { template <class U> requires Hit<T> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> int m(U); };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | no | no | yes | yes |

**kiln differs from all others.** Two declarations of which only one has a clause do not correspond, whatever the clause says: [namespace.udecl], [temp.over.link].

### Defect 8. A using-declaration beside a member with the same clause

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct Ba { template <class U> requires Hit<T> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires Hit<T> int m(U); };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | yes | no | no |

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct Ba { template <class U> int m(U) requires Hit<T>; };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> int m(U) requires Hit<T>; };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | yes | no | no |

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct Ba { template <class U> requires Hit<T> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires (Hit<T> && sizeof(U) > 0) int m(U); };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | yes | yes | yes |

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct Ba { template <class U> int m(U) requires Hit<T>; };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> int m(U) requires (Hit<T> && sizeof(U) > 0); };
M<int> m;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | yes | yes | yes |

**kiln differs from both clangs when the two clauses are the same**, leading or trailing, and matches them when they differ. The text leaves it open whether the comparison substitutes: [temp.constr.decl].

### Defect 9. An inherited constructor template beside a constructor template with the same clause

```cpp
template <class T> concept Hit = sizeof(K<T>) > 0;
template <class T> struct Ba { template <class U> requires (sizeof(U) == 99 && Hit<T>) Ba(U); };
template <class T> struct M : Ba<T> { using Ba<T>::Ba; M(); template <class U> requires (sizeof(U) == 99 && Hit<T>) M(U); };
extern M<int> &m; constexpr int s = sizeof(M<int>);
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | yes | no | no |

**kiln differs from both clangs.** g++ and kiln follow the text more closely; for a compatibility level the difference matters.

### Defect 10. Template template argument: the same plain clause written twice

```cpp
template <class T> requires (sizeof(T) > 0) struct Arg { };
template <template <class T> requires (sizeof(T) > 0) class TT> struct Z { };
Z<Arg> z;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | rejected | rejected | rejected | rejected | rejected | accepted | rejected |

**kiln 19 accepts what clang 19 and all others reject.** Atoms are identical only if they come from the same expression, [temp.constr.atomic], so the argument is more constrained than the parameter, [temp.arg.template].

### Defect 11. Template template argument: the same concept-id with a dependent member type

```cpp
template <class T> struct Q { using type = T; };
template <class T> concept Any = sizeof(T) > 0;
template <class T> requires Any<typename Q<T>::type> struct Arg { };
template <template <class T> requires Any<typename Q<T>::type> class TT> struct Z { };
Z<Arg> z;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | accepted | accepted | accepted | accepted | accepted | accepted | rejected |

```cpp
template <class T> concept Any = sizeof(T) > 0;
template <class T> requires Any<T> struct Arg { };
template <template <class T> requires Any<T> class TT> struct Z { };
Z<Arg> z;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | accepted | accepted | accepted | accepted | accepted | accepted | accepted |

**kiln 22 rejects what all others accept**, clang 22 too. Both atoms come from the one expression in the concept, with equivalent mappings, [temp.constr.atomic].

### Not only kiln

- A variable template on the right beside a using-declaration, or in an inherited constructor template: clang 22 does not instantiate it, clang 19 does. kiln 22 answers like clang 19 beside a using-declaration with clauses that differ (section 5.3).
- A template-id as a call argument: clang and kiln leave out the associated entities of its template arguments; g++ is right by my reading of [basic.lookup.argdep].

```cpp
struct X { };
int call(void (*)(int)); template <class T> void tf(int);
using Z = decltype(call(tf<K<X>>));
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | yes | yes | yes | no | no | no | no |

- A comma fold: clang substitutes from the last element, against the lexical order of [temp.deduct.general]/7.

```cpp
template <bool> struct Ei { }; template <> struct Ei<true> { using type = int; };
struct N { static constexpr bool value = false; }; template <class T> struct Y { static constexpr bool value = sizeof(K<T>) > 0; };
template <class... B> auto f(int) -> decltype((typename Ei<B::value>::type{}, ...));
template <class...> void f(...);
using Z = decltype(f<N, Y<int>>(0));
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | no | no | no | yes | yes | no | no |

- g++ 13, 14 and 16.1 crash on this valid program (internal compiler error in `push_access_scope`):

```cpp
template <class T> concept Hit = sizeof(T) > 0;
template <class T> struct M { template <class U> requires Hit<U> int m(U); template <class U> int m(U); };
template <> template <> int M<int>::m(char) { return 0; }
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20, C++26 | X | X | X | accepted | accepted | accepted | accepted |

- In C++26 g++ 14 and 16.1 substitute every element of a fold over plain operands, like kiln; only clang stops at the deciding element.

```cpp
template <> struct K<char> { };
template <class... Ts> concept C = ((sizeof(Ts) == 1 || sizeof(K<Ts>) > 0) || ...);
constexpr bool r = C<char, int>;
```

| standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 |
|---|---|---|---|---|---|---|---|
| C++20 | yes | yes | yes | yes | yes | yes | yes |
| C++26 | - | yes | yes | no | no | yes | yes |

## 8. What was not attacked

- C++11 and C++14; `-O3`, `-Og`, `-g`, sanitizers; `-fconcepts-ts`; clang with libc++; MSVC.
- Targets other than x86_64 Linux.
- Modules, precompiled headers, coroutines, expansion statements, contracts, reflection.
- Tools that build the syntax tree without code generation, such as clang-tidy or clangd, and clang's own dumps. A witness sees that a class was completed. It does not see that a compiler looked up a name in a skipped operand, or built an expression that needs no completion. "Not substituted" in this report means "nothing in it was completed".
- When a candidate that argument-dependent lookup finds is dropped before its declaration is substituted (wrong number of arguments, an early failure of deduction): whether that completes a class.
- Not run for lack of time: table (a) with `-O2 -Wall -Wextra`; the places of section 5.3 with `-O2 -Wall -Wextra` in C++26 (in C++20 they were run and agree with -O0); the additional firing twins of section 5.3 outside C++20.
- The order between the constraint check and the substitution of the parameter types of a function template.
- Rvalues, const and volatile objects in table (a); arguments whose class comes from an alias template or a default argument.
- Two or more levels of enclosing templates in section 5.3; variadic template template parameters; a friend or a using-declaration in a partial specialization; `using Base::operator T`.
- In section 5.3 the alias guide has no firing twin in clang, so it is "not measured" there. The implicit guide from a constructor of the first table (b) set has no firing twin in clang 19; clang 19 is "not measured" there. Another program for the same place fires in all seven (section 5.3, "constructor template, implicit guide").
- Compiler versions between those named; the answers of clang 19 and 22 differ in several rows, so clang 20 and 21 are open there.

## 9. How it was run

| name | version | flags |
|---|---|---|
| g++ 13 | 13.3.0 (Debian 13.3.0-16) | `-std=c++17`, `c++20`, `c++2b` |
| g++ 14 | 14.2.0 (Debian 14.2.0-19) | `-std=c++17`, `c++20`, `c++26` |
| g++ 16.1 | 16.1.0 | as g++ 14 |
| clang 19 | 19.1.7 (3+b1) | as g++ 14 |
| clang 22 | 22.1.8 (1~deb13u5) | as g++ 14 |
| kiln 19 | 1.4.0, main 301d44dbb | as g++ 14, and `-fclang-compat=19` |
| kiln 22 | the same build | as g++ 14, and `-fclang-compat=22` |

- Every call: `-S p.cpp -o -`, on x86_64 Linux, without an optimization flag, and a second time with `-O2 -Wall -Wextra` in the configurations marked O below. `-fconcepts-diagnostics-depth=9` where the row says so. No other flag. Limits per call: 8 GB of memory, 30 s.
- Programs per set and configuration (O = `-O2 -Wall -Wextra`):

| set | content | programs | configurations |
|---|---|---|---|
| a | table (a) | 1186 | C++20, C++26 |
| b | constraints and discarded statements | 1998 | C++20, C++20-O, C++23 (g++ 13 only), C++26, C++26-O (1048 programs) |
| c | further places and shapes, lambda numbers | 653 | C++20, C++20-O, C++23 (g++ 13 only), C++26, C++26-O |
| d | calls in an atom, ordinary expressions, first places | 948 | C++20, C++20-O, C++23 (g++ 13 only), C++26 |
| e | places, second list | 836 | C++20, C++20-O, C++23 (g++ 13 only), C++26 |
| f | places, third list | 864 | C++20, C++20-O, C++23 (g++ 13 only), C++26 |
| g | pack expansions | 1300 | C++17, C++17-O, C++20, C++23 (g++ 13 only), C++26 |
| h | smallest programs | 38 | C++20, C++20-O, C++23 (g++ 13 only), C++26, C++26-O |
| i | test of the rule in section 2 | 286 | C++20, C++20-O, C++23 (g++ 13 only), C++26, C++26-O |
| j | must-fire twins for the places | 308 | C++20, C++23 (g++ 13 only) |
| k | second set of pack programs | 19 | C++17, C++17-O, C++20, C++26 |
| l | attack on the short form of the rule | 218 | C++20, C++20-O, C++23 (g++ 13 only), C++26, C++26-O |
| m | completed at the definition or when tried | 150 | C++20 |

- C++23 was run for g++ 13 only, because it has no C++26. The other compilers were not run in C++23.
- The answer comes from the assembly: `seen` is an array of 50 elements when the flag is a constant, of 7 when it is not. The other witness is read from the text of the failed `static_assert`.

## Appendix A. The programs

A program is: prelude, then the lines of the row with `@` replaced, then for the friend witness `int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];`. The generated programs, one by one with the answer of every compiler, are in PROGRAMS.md.

### A.1 Prelude of the sets b, c, d, e, f, i, j and l

Witness "friend":

```cpp
struct X { };
struct O { };                      // satisfied, never sets the flag
struct N1 { char c[99]; };         // "Small" is false for it
struct Tag { }; constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } using type = int; static constexpr bool v = true; };
template <> struct K<O> { using type = int; static constexpr bool v = true; };
template <> struct K<N1> { using type = int; static constexpr bool v = true; };
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = sizeof(T) != 99;
template <class T> concept Yes2 = sizeof(T) != 98;
template <class T> concept Any = sizeof(T) > 0;
template <class T> concept Hit = sizeof(K<T>) > 0;
```

Witness "static_assert": the second line of `K` is replaced by

```cpp
template <class T> struct K { static_assert(sizeof(T) == 77, "HIT"); using type = int; static constexpr bool v = true; };
```

Error messages (set b, "diagnostics"): both witnesses in one program, and `static_assert(!__builtin_constant_p(flag(Tag{})), "FLAGGED");` at the end.

### A.2 Prelude of set a

```cpp
struct X { }; struct O { }; struct Bs { };
struct Tag { }; constexpr int flag(Tag);
struct I7 { char c[7]; }; struct I50 { char c[50]; };
template <class T> T &dv();                         // an lvalue of type T; nothing is completed
template <class T> struct K;
template <class...> struct W { };
template <template <class> class> struct TT { };
template <class T> struct DT;
template <auto> struct NP { };
template <class T> void tf(int);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } enum E { e }; struct N { }; int m; void mf(); template <class> struct In { }; };
template <> struct K<O> { enum E { e }; struct N { }; int m; void mf(); template <class> struct In { }; };
template <class T> struct DT : K<T> { };
struct D : K<O> { };
```

Witness "static_assert": `static_assert(sizeof(T) == 77, "HIT");` in the place of the friend. `$` is the argument type `K<X>` with `X`, or with `T` in a template.

The seven contexts, for the call `call(dv<K<X> *>())`:

```cpp
template <class T> struct id { using type = T; };
int call(id<K<X> *>::type &);
// evaluated
auto z = call(dv<K<X> *>());
// unevaluated
using Z = decltype(call(dv<K<X> *>()));
// requires
constexpr bool r = requires { call(dv<K<X> *>()); };
// requires in a concept
template <class T> concept C = requires { call(dv<K<T> *>()); };
constexpr bool r = C<X>;
// template, defined only
template <class T> auto f() { return call(dv<K<T> *>()); }
// template, instantiated
template <class T> auto f() { return call(dv<K<T> *>()); }
using Z = decltype(f<X>());
// template, non-dependent call, defined only
template <class T> auto f() { return call(dv<K<X> *>()); }
```

### A.3 Prelude of set g (packs)

```cpp
struct Tag { }; constexpr int flag(Tag);
struct X { };
template <bool V> struct bc { static constexpr bool value = V; };
using true_type = bc<true>; using false_type = bc<false>;
template <bool, class T = void> struct enable_if { };
template <class T> struct enable_if<true, T> { using type = T; };
template <bool C, class T = void> using __enable_if_t = typename enable_if<C, T>::type;
template <class T, class...> using __first_t = T;
template <class...> struct Types { };
struct T0 { static constexpr bool value = true; }; struct F0 { static constexpr bool value = false; };
struct NoV { }; struct Inc;
template <class T> struct Wt { friend constexpr int flag(Tag) { return 1; } static constexpr bool value = true; };
template <class T> struct Wf { friend constexpr int flag(Tag) { return 1; } static constexpr bool value = false; };
template <class T> struct Bv { static constexpr bool value = sizeof(typename T::nope) > 0; };
```

### A.4 Forms of the skipped operand (set b)

```cpp
template <class T> constexpr bool vt = sizeof(K<T>) > 0;
template <class T> constexpr bool fn() { K<T> k; return true; }
template <class T, class U> concept Is = true;
template <class T, class U> concept Is2 = sizeof(U) > 0;
// concept-id
Hit<T>
// parenthesized expression
(sizeof(K<T>) > 0)
// requires-expression, sizeof
requires { sizeof(K<T>); }
// requires-expression, type
requires { typename K<T>::type; }
// requires-expression, parameter
requires (K<T> k) { k.v; }
// nested requirement
requires { requires Hit<T>; }
// static member
K<T>::v
// variable template
vt<T>
// call of a constexpr function template
(fn<T>())
// lambda called in the atom
([] { K<T> k; return true; }())
// generic lambda called in the atom
([](auto) { K<T> k; return true; }(0))
// negated concept-id
(!Hit<T>)
// parenthesized conjunction
(Yes<T> && Hit<T>)
// parenthesized disjunction
(No<T> || Hit<T>)
// concept-id with completing argument
Any<typename K<T>::type>
// second argument completes
Is2<T, typename K<T>::type>
// noexcept
(noexcept(K<T>{}))
```

### A.5 Places of a satisfaction check (set b)

`@` is `No<T> && right`, `Yes<T> || right` for the question; `Yes<T> && right`, `No<T> || right` must fire; `No<T>`, `Yes<T>` must not.

```cpp
// concept, asked directly
template <class T> concept C = @;
constexpr bool r = C<X>;

// function template, leading clause
int f(...);
template <class T> requires @ int f(T);
int z = f(X{});

// function template, trailing clause
int f(...);
template <class T> int f(T) requires @;
int z = f(X{});

// constrained auto parameter
template <class T> concept C = @;
int f(...);
int f(C auto);
int z = f(X{});

// type-constraint
template <class T> concept C = @;
int f(...);
template <C T> int f(T);
int z = f(X{});

// class template, partial specialization
template <class T> struct P { };
template <class T> requires @ struct P<T> { };
P<X> p;

// class template, primary
template <class T> requires @ struct P { };
template <class T> concept U = requires { typename P<T>; };
constexpr bool r = U<X>;

// variable template, partial specialization
template <class T> int v = 0;
template <class T> requires @ int v<T> = 1;
int z = v<X>;

// alias template
template <class T> requires @ using A = int;
template <class T> concept U = requires { typename A<T>; };
constexpr bool r = U<X>;

// member of a class template, called
template <class T> struct M { int m(int) requires @; int m(...); };
int z = M<X>{}.m(0);

// constructor of a class template
template <class T> struct M { M(int) requires @; M(...); };
M<X> m(0);

// conversion function
template <class T> struct M { operator int() requires @; operator char(); };
int z = static_cast<int>(M<X>{});

// destructor (chosen at completion)
template <class T> struct M { ~M() requires @ { } ~M() { } };
M<X> m;

// explicit instantiation of the class
template <class T> struct M { int m(int) requires @ { return 0; } };
template struct M<X>;

// friend function of a class template
int fr(...);
template <class T> struct M { friend int fr(M, int) requires @ { return 0; } };
int z = fr(M<X>{}, 0);

// friend function template
int fr(...);
template <class T> struct M { template <class U> requires @ friend int fr(M, U) { return 0; } };
int z = fr(M<X>{}, 0);

// deduction guide
template <class T> struct D { D(...); };
template <class T> D(T) -> D<int>;
template <class T> requires @ D(T) -> D<T>;
D d(X{});

// implicit guide from a constructor
template <class T> struct D { D(T) requires @; D(...); };
template <class T> D(T) -> D<O>;
D d(X{});

// nested requirement
template <class T> concept C = requires { requires @; };
constexpr bool r = C<X>;

// return-type-requirement
template <class T> concept C = @;
template <class T> concept R = requires (T t) { { T(t) } -> C; };
constexpr bool r = R<X>;

// generic lambda, trailing clause
auto l = []<class T>(T) requires @ { };
template <class L> concept Call = requires (L l) { l(X{}); };
constexpr bool r = Call<decltype(l)>;
```

### A.6 Discarded statements (set b)

```cpp
consteval int ce(int i) { return i; }
template <class T> int da(T, int = sizeof(K<T>)) { return 0; }
template <class T> auto other() { K<T> k; return 0; }
template <class T> struct B1 { int a = sizeof(K<T>); };
void adl(void *);
template <class T> auto f() { if constexpr (No<T>) { @ } return 0; }
using Z = decltype(f<X>());

// variable
K<T> k;
// sizeof
(void)sizeof(K<T>);
// member type
typename K<T>::type t{}; (void)t;
// constexpr variable
constexpr int q = sizeof(K<T>); (void)q;
// static variable
static int q = sizeof(K<T>); (void)q;
// enumerator
enum { e = sizeof(K<T>) };
// lambda, not called
auto l = [] { K<T> k; }; (void)l;
// lambda, called
[] { K<T> k; }();
// generic lambda, called
[](auto) { K<T> k; }(0);
// lambda parameter type
auto l = [](K<T> k) { }; (void)l;
// local class with a member
struct L { K<T> k; }; L l; (void)l;
// local class, body of its member function
struct L { static auto m() { K<T> k; return 0; } }; L::m();
// static_assert
static_assert(sizeof(K<T>) > 0);
// immediate invocation
(void)ce(sizeof(K<T>));
// default argument of a call
da(T{});
// call of a function with a deduced return type
(void)other<T>();
// nested if constexpr, condition
if constexpr (Hit<T>) { }
// constrained placeholder
Hit auto h = T{}; (void)h;
// structured binding
auto [a] = B1<T>{}; (void)a;
// ADL call
K<T> *p = nullptr; adl(p);
// requires-expression
(void)requires { sizeof(K<T>); };
// type alias
using Z = typename K<T>::type; Z z{}; (void)z;
```

### A.7 Places of section 5.3

`@` is `(No<U> && right)`, `(Yes<U> || right)`; in the twin `(Yes<U> && right)`. Where the clause belongs to a function that is not a template, `<T>` stands for `<U>`.

```cpp
// friend function template
template <class T> struct M { template <class U> requires @ friend int fr(M, U) { return 0; } };
M<X> m;
// twin: int z = fr(m, O{});

// friend function template, declaration only
template <class T> struct M { template <class U> requires @ friend int fr(M, U); };
M<X> m;
// twin: int z = fr(m, O{});

// friend function, not a template
template <class T> struct M { friend int fr(M, int) requires @ { return 0; } };
M<X> m;
// twin: int z = fr(m, 0);

// member function, not a template
template <class T> struct M { int m(int) requires @; };
M<X> m;
// twin: int z = m.m(0);

// friend class template
template <class T> struct M { template <class U> requires @ friend struct FC; };
M<X> m;

// member template
template <class T> struct M { template <class U> requires @ int m(U); };
M<X> m;
// twin: int z = m.m(O{});

// member template, trailing clause
template <class T> struct M { template <class U> int m(U) requires @; };
M<X> m;
// twin: int z = m.m(O{});

// member class template
template <class T> struct M { template <class U> requires @ struct In { }; };
M<X> m;
// twin: M<X>::In<O> i;

// partial specialization of a member class template
template <class T> struct M { template <class U> struct In { }; template <class U> requires @ struct In<U> { }; };
M<X> m;
// twin: M<X>::In<O> i;

// member variable template
template <class T> struct M { template <class U> requires @ static constexpr int q = 1; };
M<X> m;
// twin: int z = M<X>::q<O>;

// member alias template
template <class T> struct M { template <class U> requires @ using A = int; };
M<X> m;
// twin: M<X>::A<O> i;

// generic lambda in a function template
template <class T> auto f() { return []<class U>(U) requires @ { return 0; }; }
auto l = f<X>();
// twin: int z = l(O{});

// generic lambda, leading clause
template <class T> auto f() { return []<class U> requires @ (U) { return 0; }; }
auto l = f<X>();
// twin: int z = l(O{});

// using-declaration that brings a member template
template <class T> struct Ba { template <class U> requires @ int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires (@ && Yes2<U>) int m(U); };
M<X> m;
// twin: int z = m.m(O{});

// template template parameter of a member template
template <class> struct Arg { };
template <class T> struct M { template <template <class U> requires @ class TT> struct Z { }; };
M<X>::Z<Arg> z;

// two member templates that differ in the clause, class instantiated
template <class T> struct M { template <class U> requires @ int m(U); template <class U> int m(U); };
M<X> m;

// two member templates, both viable, called
template <class T> struct M { template <class U> requires @ int m(U); template <class U> requires (@ && Yes2<U>) int m(U); int m(...); };
int z = M<X>{}.m(O{});

// constructor template, implicit guide
template <class T> struct D { template <class U> requires @ D(T, U); D(...); };
template <class T, class U> D(T, U, ...) -> D<O>;
D d(X{}, O{});

// member template defined out of the class, class instantiated
template <class T> struct M { template <class U> requires @ int m(U); };
template <class T> template <class U> requires @ int M<T>::m(U) { return 0; }
M<X> m;

// nested class template defined out of the class
template <class T> struct M { template <class U> requires @ struct In; };
template <class T> template <class U> requires @ struct M<T>::In { };
M<X> m;

// explicit instantiation of the class
template <class T> struct M { template <class U> requires @ int m(U) { return 0; } };
template struct M<X>;

// explicit specialization of the class
template <class T> struct M { template <class U> requires @ int m(U) { return 0; } };
template <> struct M<X> { };
M<X> m;

// member template of a member class
template <class T> struct M { struct N { template <class U> requires @ int m(U); }; };
M<X>::N n;

// derived class, no using-declaration
template <class T> struct Ba { template <class U> requires @ int m(U); };
template <class T> struct M : Ba<T> { template <class U> requires @ int m(U); };
M<X> m;

// conversion function template
template <class T> struct M { template <class U> requires @ operator U(); };
M<X> m;

// local class with a generic lambda
template <class T> auto f() { struct L { decltype([]<class U>(U) requires @ { }) l; }; return L{}; }
auto l = f<X>();

// using-declaration, member function that is not a template
template <class T> struct Ba { int m(int) requires @; };
template <class T> struct M : Ba<T> { using Ba<T>::m; int m(int) requires (@ && Yes2<T>); };
M<X> m;

// explicit instantiation of a function template
template <class T> requires @ int f(T) { return 0; }
template <class T> int f(T) { return 1; }
template int f(X);

// explicit specialization of a function template
template <class T> requires @ int f(T);
template <class T> int f(T);
template <> int f(X);

// address of an overload set
template <class T> requires @ int f(T);
template <class T> int f(T);
int (*p)(X) = f;

// template template argument, clause on the argument
template <class T> requires @ struct Arg { };
template <template <class T> requires @ class TT> struct Z { };
Z<Arg> z;

// two member functions that differ in the clause, class instantiated
template <class T> struct M { int m() requires @; int m(); };
M<X> m;

// friend declared by two classes
template <class T> struct M { friend int fr(M, int) requires @ { return 0; } };
M<X> m; M<O> n;

// virtual-free override by hiding
template <class T> struct Ba { int m() requires @; };
template <class T> struct M : Ba<T> { int m() requires @; };
M<X> m;

// copy constructor of a class template, used
template <class T> struct M { M() = default; M(const M &) requires @; M(const M &); };
M<X> a; M<X> b = a;

// defaulted special member
template <class T> struct M { M() requires @ = default; M() { } };
M<X> a;

// explicit specialization of a member template
template <class T> struct M { template <class U> requires @ int m(U); template <class U> int m(U); };
template <> template <> int M<X>::m(O) { return 0; }

// explicit instantiation of a member template
template <class T> struct M { template <class U> requires @ int m(U) { return 0; } template <class U> int m(U) { return 1; } };
template int M<X>::m(O);

// alias guide
template <class T, class U> struct D { D(T, U) requires @; D(...); };
template <class T, class U> D(T, U, ...) -> D<O, O>;
template <class V, class W> using Al = D<V, W>;
Al d(X{}, O{});

// friend function template, trailing clause
template <class T> struct M { template <class U> friend int fr(M, U) requires @ { return 0; } };
M<X> m;

// friend function template, class only completed, never an object
template <class T> struct M { template <class U> requires @ friend int fr(M, U) { return 0; } };
constexpr int s = sizeof(M<X>);

// friend function template, class only named
template <class T> struct M { template <class U> requires @ friend int fr(M, U) { return 0; } };
extern M<X> *m;

// using-declaration, no member of the same signature
template <class T> struct Ba { template <class U> requires @ int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; int m(int, int); };
M<X> m;

// using-declaration, clause on the base member only
template <class T> struct Ba { template <class U> requires @ int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> int m(U); };
M<X> m;

// using-declaration, clause on the derived member only
template <class T> struct Ba { template <class U> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires @ int m(U); };
M<X> m;

// using-declaration, trailing clauses
template <class T> struct Ba { template <class U> int m(U) requires @; };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> int m(U) requires @; };
M<X> m;

// using-declaration, base class not dependent
struct Ba { template <class U> int m(U); };
template <class T> struct M : Ba { using Ba::m; template <class U> requires @ int m(U); };
M<X> m;

// inherited constructor template
template <class T> struct Ba { template <class U> requires @ Ba(U); };
template <class T> struct M : Ba<T> { using Ba<T>::Ba; M(); template <class U> requires @ M(U); };
M<X> m;

// two partial specializations of a member class template
template <class T> struct M { template <class U> struct In { }; template <class U> requires @ struct In<U> { }; template <class U> requires @ struct In<U *> { }; };
M<X>::In<O *> i;

// deduction guide of a member class template
template <class T> struct M { template <class U> struct I { I(...); }; template <class U> I(U) -> I<int>; template <class U> requires @ I(U) -> I<U>; };
M<X>::I i(O{});

// template template parameter, member alias template
template <class> struct Arg { };
template <class T> struct M { template <template <class U> requires @ class TT> using A = int; };
M<X>::A<Arg> z;

// template template parameter, member function template
template <class> struct Arg { };
template <class T> struct M { template <template <class U> requires @ class TT> int m(); };
M<X> m;
int z = m.m<Arg>();

// template template parameter, class only instantiated
template <class T> struct M { template <template <class U> requires @ class TT> struct Z { }; };
M<X> m;

// member variable template, defined out of the class
template <class T> struct M { template <class U> requires @ static int q; };
template <class T> template <class U> requires @ int M<T>::q = 1;
M<X> m;

// generic lambda as a default member initializer
template <class T> struct M { int i = ([]<class U>(U) requires @ { }, 0); };
M<X> m;

// generic lambda as a default argument
template <class T> int f(T, int = ([]<class U>(U) requires @ { }, 0)) { return 0; }
int z = f(X{});

// constrained auto parameter of a member
template <class T> struct M { int m(Cn<T> auto); };
M<X> m;

// constrained auto parameter of a member, called
template <class T> struct M { int m(Cn<T> auto); int m(...); };
int z = M<X>{}.m(O{});

// type-constraint of a member template
template <class T> struct M { template <Cn<T> U> int m(U); };
M<X> m;

// type-constraint of a friend function template
template <class T> struct M { template <Cn<T> U> friend int fr(M, U) { return 0; } };
M<X> m;

// friend with a constrained auto parameter
template <class T> struct M { friend int fr(M, Cn<T> auto) { return 0; } };
M<X> m;

// clause Cn<U, T> of a friend function template
template <class T> struct M { template <class U> requires Cn<U, T> friend int fr(M, U) { return 0; } };
M<X> m;

// clause Cn<U, T> and a using-declaration
template <class T> struct Ba { template <class U> requires Cn<U, T> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires Cn<U, T> int m(U); };
M<X> m;

// type-constraints and a using-declaration
template <class T> struct Ba { template <Cn<T> U> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <Cn<T> U> int m(U); };
M<X> m;

// clause Cn<U, T> of a template template parameter
template <class> struct Arg { };
template <class T> struct M { template <template <class U> requires Cn<U, T> class TT> struct Z { }; };
M<X>::Z<Arg> z;

// type-constraint in a template template parameter
template <class> struct Arg { };
template <class T> struct M { template <template <Cn<T> U> class TT> struct Z { }; };
M<X>::Z<Arg> z;

// constrained member template as a template template argument
template <class T> struct M { template <class U> requires Cn<U, T> struct In { }; };
template <template <class U> requires Cn<U, X> class TT> struct Z { };
Z<M<X>::In> z;

// subsumption between member templates
template <class T> struct M { template <class U> requires Cn<U, T> int m(U); template <class U> requires (Cn<U, T> && Yes2<U>) int m(U); int m(...); };
int z = M<X>{}.m(O{});
```

The last group uses `template <class U, class T> concept Cn = @;`.

### A.8 Test of the rule (set i)

`@` is `(No<T> && right)`, with `right` made of the member's own parameter `U`.

```cpp
// friend function template
template <class T> struct M { template <class U> requires @ friend int fr(M, U) { return 0; } };
M<X> m; int fr(...);
int z = fr(m, X{});

// friend class template
template <class T> struct M { template <class U> requires @ friend struct FC; };
M<X> m;

// template template parameter of a member template
template <class> struct Arg { };
template <class T> struct M { template <template <class U> requires @ class TT> struct Z { }; };
M<X>::Z<Arg> z;

// using-declaration, leading clauses
template <class T> struct Ba { template <class U> requires @ int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires @ int m(U); int m(...); };
M<X> m;
int z = m.m(X{});

// using-declaration, trailing clauses
template <class T> struct Ba { template <class U> int m(U) requires @; };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> int m(U) requires @; int m(...); };
M<X> m;
int z = m.m(X{});

// using-declaration, clause on the derived member only
template <class T> struct Ba { template <class U> int m(U); };
template <class T> struct M : Ba<T> { using Ba<T>::m; template <class U> requires @ int m(U); int m(...); };
M<X> m;
int z = m.m(X{});

// inherited constructor template
template <class T> struct Ba { template <class U> requires @ Ba(U); };
template <class T> struct M : Ba<T> { using Ba<T>::Ba; M(); template <class U> requires @ M(U); M(...); };
constexpr int s = sizeof(M<X>);
M<X> z(X{});

// member template
template <class T> struct M { template <class U> requires @ int m(U); int m(...); };
M<X> m;
int z = m.m(X{});

// generic lambda
template <class T> auto f() { return []<class U>(U) requires @ { return 0; }; }
auto l = f<X>();
template <class L> concept Callable = requires (L c) { c(X{}); };
constexpr bool z = Callable<decltype(l)>;
```

### A.9 Attack on the rule (set l)

In A.8 the class gets one of these members, and `@` one of these operands:

```cpp
// through a member type of the class: sizeof(Z) > 0, Z = K<T>
using Z = K<T>;   // @ is (No<U> && (sizeof(Z) > 0))
// through a member type of the class: Hit<TT>, TT = T
using TT = T;   // @ is (No<U> && Hit<TT>)
// through a static member: sizeof(*pk) > 0
static K<T> *pk;   // @ is (No<U> && (sizeof(*pk) > 0))
```

Operands in `C = No<T> && @`, `C = Yes<T> || @` and in the clause of a function template:

```cpp
template <class T> constexpr bool vt = sizeof(K<T>) > 0;
template <class T, class U> concept D2 = No<T> && Any<U>;
template <class T, class U> concept Two = sizeof(T) + sizeof(U) > 0;
// names T and has a part without a parameter: sizeof(T) + sizeof(K<X>) > 0
(sizeof(T) + sizeof(K<X>) > 0)
// names T and has a part without a parameter: argument Two<T, K<X>::type>
Two<T, K<X>::type>
// names T and has a part without a parameter: requires { typename K<X>::type; T{}; }
requires { typename K<X>::type; T{}; }
// names T and has a part without a parameter: sizeof(T) > 0 || Hit<X>, ordinary ||
(bool(sizeof(T) == 0 || Hit<X>))
// names no parameter: sizeof(K<X>) > 0
(sizeof(K<X>) > 0)
// names no parameter: Hit<X>
Hit<X>
// every part names T: sizeof(T) + sizeof(K<T>) > 0
(sizeof(T) + sizeof(K<T>) > 0)
```

### A.10 At the definition or when tried (set m)

`@` is one of: `K<X>()`, `val()`, `(K<X> *)nullptr + 1`, `noexcept(K<X>())`, `sizeof(K<X>)`, `K<X>{}`, `(K<X> *)nullptr`.

```cpp
K<X> val(); int g(...); struct Q { typedef int nope; };
// function, beside a dependent part, only declared
template <class U> auto touch(U) -> decltype(@, typename U::nope());
// function, beside a dependent part, tried
template <class U> auto touch(U) -> decltype(@, typename U::nope());
int touch(...);
int z = sizeof(touch(X{}));
// function, whole operand of decltype, only declared
template <class U> auto touch(U) -> decltype(@);
// concept, whole atom without a parameter, only defined
template <class T> concept C = No<T> && (sizeof((@, 1)) > 0);
// concept, whole atom without a parameter, skipped
template <class T> concept C = No<T> && (sizeof((@, 1)) > 0);
constexpr bool r = C<X>;
// concept, whole atom without a parameter, evaluated
template <class T> concept C = Yes<T> && (sizeof((@, 1)) > 0);
constexpr bool r = C<X>;
// concept, beside a dependent part, only defined
template <class T> concept C = No<T> && (sizeof((@, T{}, 1)) > 0);
// concept, beside a dependent part, skipped
template <class T> concept C = No<T> && (sizeof((@, T{}, 1)) > 0);
constexpr bool r = C<X>;
// concept, beside a dependent part, evaluated
template <class T> concept C = Yes<T> && (sizeof((@, T{}, 1)) > 0);
constexpr bool r = C<X>;
// concept, beside sizeof(T) without a comma, skipped
template <class T> concept C = No<T> && (sizeof(@) + sizeof(T) > 0);
constexpr bool r = C<X>;
// concept, beside sizeof(T) without a comma, evaluated
template <class T> concept C = Yes<T> && (sizeof(@) + sizeof(T) > 0);
constexpr bool r = C<X>;
```

### A.11 Pack expansions (set g)

`#` is the pack.

```cpp
// __and_fn (library text)
template <class... _Bn> auto __and_fn(int) -> __first_t<true_type, __enable_if_t<bool(_Bn::value)>...>;
template <class... _Bn> auto __and_fn(...) -> false_type;
using Z = decltype(__and_fn<#>(0));

// __or_fn (library text)
template <class... _Bn> auto __or_fn(int) -> __first_t<false_type, __enable_if_t<!bool(_Bn::value)>...>;
template <class... _Bn> auto __or_fn(...) -> true_type;
using Z = decltype(__or_fn<#>(0));

// __and_ class
template <class... _Bn> auto __and_fn(int) -> __first_t<true_type, __enable_if_t<bool(_Bn::value)>...>;
template <class... _Bn> auto __and_fn(...) -> false_type;
template <class... _Bn> struct __and_ : decltype(__and_fn<_Bn...>(0)) { };
bool z = __and_<#>::value;

// __or_ class
template <class... _Bn> auto __or_fn(int) -> __first_t<false_type, __enable_if_t<!bool(_Bn::value)>...>;
template <class... _Bn> auto __or_fn(...) -> true_type;
template <class... _Bn> struct __or_ : decltype(__or_fn<_Bn...>(0)) { };
bool z = __or_<#>::value;

// installed <type_traits>, std::__and_
#include <type_traits>
bool z = std::__and_<#>::value;

// installed <type_traits>, std::__or_
#include <type_traits>
bool z = std::__or_<#>::value;

// installed <type_traits>, std::conjunction
#include <type_traits>
bool z = std::conjunction<#>::value;

// installed <type_traits>, std::disjunction
#include <type_traits>
bool z = std::disjunction<#>::value;

// without the conversion bool()
template <class... B> auto fn(int) -> __first_t<true_type, __enable_if_t<B::value>...>;
template <class...> auto fn(...) -> false_type;

using Z = decltype(fn<#>(0));

// typename enable_if<>::type instead of the alias
template <class... B> auto fn(int) -> __first_t<true_type, typename enable_if<bool(B::value)>::type...>;
template <class...> auto fn(...) -> false_type;

using Z = decltype(fn<#>(0));

// leading return type
template <class... B> __first_t<true_type, __enable_if_t<bool(B::value)>...> fn(int);
template <class...> false_type fn(...);
using Z = decltype(fn<#>(0));

// default template argument
template <class... B, class = __first_t<void, __enable_if_t<bool(B::value)>...>> true_type fn(int);
template <class...> false_type fn(...);
using Z = decltype(fn<#>(0));

// function parameter type
template <class... B> true_type fn(__first_t<int, __enable_if_t<bool(B::value)>...>);
template <class...> false_type fn(...);
using Z = decltype(fn<#>(0));

// function parameter type, class template argument list
template <class... B> true_type fn(Types<__enable_if_t<bool(B::value)>...> *);
template <class...> false_type fn(...);
using Z = decltype(fn<#>(nullptr));

// parameter list of a function type
template <class... B> true_type fn(void (*)(__enable_if_t<bool(B::value), int>...));
template <class...> false_type fn(...);
using Z = decltype(fn<#>(nullptr));

// class template argument list, return type
template <class... B> auto fn(int) -> Types<__enable_if_t<bool(B::value)>...>;
template <class...> auto fn(...) -> false_type;

using Z = decltype(fn<#>(0));

// partial specialization
template <class, class...> struct S : false_type { };
template <class... B> struct S<__first_t<void, __enable_if_t<bool(B::value)>...>, B...> : true_type { };
bool z = S<void, #>::value;

// comma fold in decltype
template <class... B> auto fn(int) -> decltype((__enable_if_t<bool(B::value), int>{}, ...), true_type{});
template <class...> auto fn(...) -> false_type;

using Z = decltype(fn<#>(0));

// conjunction fold in one enable_if
template <class... B> auto fn(int) -> __first_t<true_type, __enable_if_t<(bool(B::value) && ...)>>;
template <class...> auto fn(...) -> false_type;

using Z = decltype(fn<#>(0));

// pack deduced, call without argument-dependent lookup
template <class... B> auto fn(Types<B...> *) -> __first_t<true_type, __enable_if_t<bool(B::value)>...>;
template <class... B> auto fn(...) -> false_type;
using Z = decltype((fn)(static_cast<Types<#> *>(nullptr)));

// no fallback overload, void_t detection
template <class... B> auto fn(int) -> __first_t<true_type, __enable_if_t<bool(B::value)>...>;
template <class...> using vt = void; template <class...> struct Li;
template <class T, class = void> struct S : false_type { };
template <class... B> struct S<Li<B...>, vt<decltype(fn<B...>(0))>> : true_type { };
bool z = S<Li<#>>::value;

// two packs in one expansion
template <class... A> struct L { template <class... B> static auto h(int) -> __first_t<true_type, __enable_if_t<bool(B::value), A>...>; template <class...> static auto h(...) -> false_type; };
using Z = decltype(L<%>::h<#>(0));

// pack of the enclosing class
template <class... A> struct L { template <class C> static auto g(int) -> __first_t<true_type, C, __enable_if_t<bool(A::value)>...>; template <class C> static auto g(...) -> false_type; };
using Z = decltype(L<#>::template g<int>(0));

// pack of the enclosing class, element dependent on both
template <class T, class U> struct Sel { static constexpr bool value = T::value; };
template <class... A> struct L { template <class C> static auto g(int) -> __first_t<true_type, __enable_if_t<bool(Sel<A, C>::value)>...>; template <class C> static auto g(...) -> false_type; };
using Z = decltype(L<#>::template g<int>(0));

// two expansions, the first fails
template <class... B> auto fn(int) -> __first_t<true_type, __enable_if_t<bool(B::value)>..., typename enable_if<sizeof(B) != 0>::type...>;
template <class...> auto fn(...) -> false_type;

using Z = decltype(fn<#>(0));
```
