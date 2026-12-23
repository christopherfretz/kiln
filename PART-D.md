# WP-5763, part (d): candidates that the lookup finds and that are dropped. At which stage does one complete a class?

A continuation of the measured report WP-5752 for a tooling client; the same witnesses, compilers and words. **yes**: `K<X>` was completed. **no**: it was not. All cells are (run); explanations are (read), with section numbers of the C++ draft from memory.

Size: 907 programs, 15477 compiler runs, C++17, C++20 and C++23, no optimization flag. No timeout, no crash.

## Answer

**"Found" is the right set, not "tried": every completion that a candidate named by the call caused came from a candidate that the lookup had found, while the set of candidates that are tried differs between the compilers; but four kinds of completion are made without such a candidate, and there "found" is not enough** (section 2).

- *Why not "tried".* A found candidate is dropped before it completes anything if the number of arguments or the explicit template arguments do not fit, or if deduction fails first. Whether it is tried after that depends on the compiler and its version: g++ and clang 22 skip every template when a function that is not a template fits exactly, clang 19 does not. g++ 16.1 and clang look at a non-dependent parameter before the constraint, g++ 13 and 14 after it. g++ 13 alone deduces before it counts the arguments. A list of tried candidates is therefore true for one compiler only. "Found" covers all of them and costs at most needless triggers.
- *The found set of which compiler?* In one place the lookups differ: beside a using-declaration g++ finds a member template that clang and kiln take as hidden (section 2.1). A found set recorded by kiln lacks it.
- *Operators.* The found set must include the rewritten candidates: `operator==` for `!=`, `operator<=>` for `<`.
- *Not "viable" either.* Most completions here come from a candidate that is NOT viable.
- *kiln* gives in every program the answer of the clang whose level it has: no difference in 4422 comparisons.

## 1. By stage

The call is `touch(e)` with an lvalue of the class `acme::E`; the candidate stands in `acme` and is found by argument-dependent lookup, if the row does not say otherwise. Always selected instead: `touch(...)`, or the function that the row names; a further program per row checks that. Every cell stands for a plain call and for a call in an instantiated template, with both witnesses (four programs; two where a template makes no sense). "Must-fire twin": the same candidate, not dropped at this stage; "fires" means yes in all seven in every run. Rows that are "yes" need none; "no candidate but the fallback" in section 2 is their negative control. `Bt` is the base class template of `K`; to deduce `Bt<U> *` from `K<X> *` the compiler must complete `K<X>`.


### 1.1 The argument does not convert to the parameter

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| parameter const K&lt;X> &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| parameter K&lt;X> | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| parameter K&lt;X> &amp;&amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| parameter K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | the first row of this table |
| parameter K&lt;X> * | C++17, C++20, C++23 | no | no | no | no | no | no | no | the first row of this table |
| parameter K&lt;X> *const &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | the first row of this table |
| parameter int (&amp;)(K&lt;X>) | C++17, C++20, C++23 | no | no | no | no | no | no | no | the first row of this table |
| first parameter does not fit, second is const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| first parameter is const K&lt;X> &amp;, second does not fit | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| deleted function, const K&lt;X> &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| explicit constructor K(acme::E &amp;), const K&lt;X> &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| explicit constructor K(acme::E &amp;), by value | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| found by ordinary lookup, const K&lt;X> &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| hidden friend of the argument class, const K&lt;X> &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |

A parameter by value or by reference to const, or an rvalue reference, asks for the constructors of `K<X>`: [over.best.ics]. An lvalue reference and a pointer do not. `= delete` and `explicit` change nothing: both are looked at only after the constructors were listed. All seven stop at the first parameter that does not fit, so the order of the parameters decides.


### 1.2 The number of arguments does not fit

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| too few arguments, const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too many arguments, const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too few arguments, K&lt;X> | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too many arguments, K&lt;X> | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too few arguments, template, K in the return type | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too many arguments, template, K in the return type | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too few arguments, template, non-dependent const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| too few arguments, deduction of Bt&lt;U> * from K&lt;X> * | C++17, C++20, C++23 | yes | no | no | no | no | no | no | fires |
| too many arguments, deduction of Bt&lt;U> * from K&lt;X> * | C++17, C++20, C++23 | yes | no | no | no | no | no | no | fires |
| deleted, too few arguments | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| unary operator, the candidate is binary | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |

The count comes first, [over.match.viable]. The one exception is g++ 13: it deduces a template before it counts. The fallbacks alone do not complete the class (negative controls in section 2). A template whose `K<U>` stands only in the return type is dropped by the count in g++ 13 too.


### 1.3 Explicit template arguments do not fit

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| not a template | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| a type for a non-type parameter | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| one argument too many | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| a later parameter cannot be deduced | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| substitution of the explicit argument fails, K&lt;A> before the failure | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| substitution of the explicit argument fails, K&lt;A> after the failure | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |

The call is `touch<int>(e)`; an ordinary function template `touch` takes it. A function that is not a template is dropped at once. Explicit arguments are substituted from left to right, so a completion before the failure happens.


### 1.4 Deduction or substitution fails

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| deduction fails before the non-dependent const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| deduction fails after the non-dependent const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| a template parameter is in no function parameter | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| deduction fails before Bt&lt;U> * meets K&lt;X> * | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| Bt&lt;U> * meets K&lt;X> *, then deduction fails | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| substitution fails before K&lt;U> | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| K&lt;U> before the substitution fails | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| substitution fails, non-dependent const K&lt;X> &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| non-dependent parameter does not fit, K&lt;U> in the return type | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| non-dependent parameter does not fit, K&lt;U> in a default template argument | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| dependent parameter does not fit, K&lt;U> in the return type | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |

Order in all seven: deduction from all parameters, default template arguments, then the conversions of the parameters that do not depend on a template parameter, then the function type with its return type ([temp.deduct.call], [temp.deduct.general]). So a parameter `const K<X> &` completes nothing if any other parameter fails in deduction, before or after it. But a deduction that itself completes a class does so before a later parameter fails.


### 1.5 The constraint fails

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| non-dependent const K&lt;X> &amp;, leading clause | C++20, C++23 | no | no | yes | yes | yes | yes | yes | fires |
| non-dependent const K&lt;X> &amp;, trailing clause | C++20, C++23 | no | no | yes | yes | yes | yes | yes | fires |
| non-dependent const K&lt;X> &amp;, type-constraint | C++20, C++23 | no | no | yes | yes | yes | yes | yes | fires |
| dependent parameter const K&lt;U> &amp;, not deduced | C++20, C++23 | no | no | no | no | no | no | no | fires |
| K&lt;U> in the return type | C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| K&lt;U> in a default template argument | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| K&lt;U> in the constraint that fails | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| K&lt;U> in a constraint after the one that fails | C++20, C++23 | no | no | no | no | no | no | no | fires |
| friend that is not a template, const K&lt;X> &amp; | C++20, C++23 | no | no | no | no | no | no | no | fires |
| too few arguments, K&lt;U> in the constraint | C++20, C++23 | no | no | no | no | no | no | no | fires |

Three groups. g++ 13 and 14 check the constraint before every parameter type. g++ 16.1, clang 22 and kiln 22 first convert to the parameters that do not depend, then check the constraint, then form the rest (CWG 2369 and its follow-up). clang 19 and kiln 19 also form the return type before the constraint. A default template argument is formed before the constraint in all seven. For a function that is not a template the constraint comes before the conversions in all seven.


### 1.6 A better candidate exists

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| const K&lt;X> &amp;; exact function declared first | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| const K&lt;X> &amp;; exact function declared last | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| const K&lt;X> &amp;; exact function by ordinary lookup | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| const K&lt;X> &amp;, viable; exact function declared first | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| const K&lt;X> &amp;, viable; exact function declared last | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| const K&lt;X> &amp;, viable; exact function by ordinary lookup | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| template, K&lt;U> in the return type; exact function declared first | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template, K&lt;U> in the return type; exact function declared last | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template, K&lt;U> in the return type; exact function by ordinary lookup | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template, K&lt;U> in a default template argument; exact function declared first | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template, K&lt;U> in a default template argument; exact function declared last | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template, K&lt;U> in a default template argument; exact function by ordinary lookup | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template that would also be exact, const U &amp;, K&lt;U> in the return type; exact function declared first | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template that would also be exact, const U &amp;, K&lt;U> in the return type; exact function declared last | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| template that would also be exact, const U &amp;, K&lt;U> in the return type; exact function by ordinary lookup | C++17, C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| const K&lt;X> &amp;; the exact one is a template | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| deleted const K&lt;X> &amp;, viable; exact function | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| template, constraint K&lt;U>; exact function | C++20, C++23 | no | no | no | yes | no | yes | no | fires |
| const K&lt;X> &amp; beside a function exact in two arguments | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| template const U &amp;, K&lt;U> in the return type; function const E &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |

A function that is not a template is always tried, whatever else fits exactly. A template is skipped by all g++ and by clang 22 and kiln 22 if a function that is not a template fits exactly, in either order of declaration; clang 19 and kiln 19 try it. "Exactly" excludes a parameter `const E &` for an lvalue that is not const: then all seven try the template. This rule appears to be an optimization of the compilers; I know of no wording in the draft for it.


### 1.7 Operators

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| e == o, candidate (const K&lt;X> &amp;, const O &amp;) | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| e == o, candidate (const O &amp;, const K&lt;X> &amp;): only the reversed form can fit | C++17 | no | no | no | no | no | no | no | fires |
| e == o, candidate (const O &amp;, const K&lt;X> &amp;): only the reversed form can fit | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| e != o, candidate operator==(const K&lt;X> &amp;, const O &amp;) | C++17 | no | no | no | no | no | no | no | fires |
| e != o, candidate operator==(const K&lt;X> &amp;, const O &amp;) | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| e != o, candidate operator==(const O &amp;, const K&lt;X> &amp;) | C++17 | no | no | no | no | no | no | no | fires |
| e != o, candidate operator==(const O &amp;, const K&lt;X> &amp;) | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| e != o, operator== and operator!= both with (const O &amp;, const K&lt;X> &amp;) | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| e &lt; o, candidate operator&lt;=>(const K&lt;X> &amp;, const O &amp;) | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |
| e &lt; o, candidate operator&lt;=>(const O &amp;, const K&lt;X> &amp;) | C++20, C++23 | yes | yes | yes | yes | yes | yes | yes | fires |

From C++20 on the lookup for `!=` also finds `operator==`, and the one for `<` finds `operator<=>`, with the operands in both orders ([over.match.oper]). A record of the found set must list these too, under the name they have. An `operator!=` with the same parameters switches off the reversed `==`.

## 2. Where "found" is not enough

### 2.1 Hidden, or not found

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| hidden by a function of an inner namespace | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| hidden by a using-declaration of an inner namespace | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| member of a base class, hidden by the name in the derived class | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| member found, so no argument-dependent lookup | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| function object found, so no argument-dependent lookup | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| parenthesized name, so no argument-dependent lookup | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| qualified name | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| using-declaration, hidden by a member template with the same parameters and another return type | C++17, C++20, C++23 | yes | yes | yes, rejected | no | no | no | no | fires |
| using-declaration, member template with the same parameters, K&lt;U> in a default template argument | C++17, C++20, C++23 | yes | yes | yes, rejected | no | no | no | no | fires |
| namespace that is not associated | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| friend of a class that is not associated | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| declared after the call | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| declared between the template and its instantiation, in an associated namespace | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| declared between the template and its instantiation, global namespace | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |

A candidate that the lookup does not find completes nothing, with one exception, and it is a difference in the lookup itself:

- **A using-declaration beside a member template with the same parameters but another return type, or another default template argument.** clang and kiln let the member hide the one from the base class, so it is not found. g++ finds and tries it: g++ 13 and 14 select the member, g++ 16.1 calls the program ambiguous. The found set of kiln or clang lacks a candidate that g++ tries. The same is known for a template-id as an argument, `call(tf<K<X>>)`: g++ takes its associated classes, clang and kiln do not (WP-5752, section 4.2).
- A call in a template finds, by argument-dependent lookup, also what is declared between the template and its instantiation. The set must come from the instantiation, not from the definition.
- If two functions that are not templates have the same parameter types, the one that hides has the same `K<X>` in its parameters. No program can tell which of the two completed it, and for a client nothing is lost.

### 2.2 Completed by something other than a candidate of that name

| candidate | standard | g++ 13 | g++ 14 | g++ 16.1 | clang 19 | clang 22 | kiln 19 | kiln 22 | must-fire twin |
|---|---|---|---|---|---|---|---|---|---|
| the lookup itself: K&lt;X> is an associated class, no candidate names it | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| constructor template of the parameter class | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| the same, but too few arguments for touch | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| constructor Pc(const K&lt;X> &amp;) of the parameter class | C++17, C++20, C++23 | no | no | no | no | no | no | no | none of its own |
| conversion function template of the argument, parameter Bs | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| conversion function of the argument to K&lt;X> &amp;, parameter const Bs &amp; | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| explicit conversion function of the argument to K&lt;X> &amp;, parameter const Bs &amp; | C++17, C++20, C++23 | no | no | no | no | no | no | no | the row above |
| K&lt;X>() without a parameter in the return type, template not found | C++17, C++20, C++23 | no | no | no | yes | yes | yes | yes | the row below |
| K&lt;X>() without a parameter in the return type, template found | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| no candidate but the fallback | C++17, C++20, C++23 | no | no | no | no | no | no | no | negative control |
| friend of a class that the lookup itself completes | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| call without a parameter in a template that is only defined | C++17, C++20, C++23 | yes | yes | yes | yes | yes | yes | yes |  |
| dependent call in a class template that is only defined | C++17, C++20, C++23 | no | no | no | no | no | no | no | fires |
| no candidate but the fallbacks of the Bt&lt;U> * rows, one argument | C++17, C++20, C++23 | no | no | no | no | no | no | no | negative control |
| no candidate but the fallbacks of the Bt&lt;U> * rows, two arguments | C++17, C++20, C++23 | no | no | no | no | no | no | no | negative control |
| operator, no candidate but the fallback | C++17, C++20, C++23 | no | no | no | no | no | no | no | negative control |

Four kinds of completion are in no list of found candidates of the name:

1. **The lookup itself.** It completes the associated classes, and the friends of a class completed in this way are then found.
2. **Constructors and conversion functions** that are tried while a found candidate is tried: `touch(Pc)` with a constructor template of `Pc`, or a conversion function of the argument. They belong to a second overload resolution inside the first one. It runs only if a found candidate gets as far as the conversion of that argument.
3. **The definition of a template** in clang and kiln: a part without a template parameter, `decltype(K<X>(), typename U::nope())`, is completed when the template is declared, found or not. g++ completes it only when the template is found and tried. So for g++ the found set is the only trace of it.
4. **A call without a template parameter in a template that is never instantiated**: its candidates are found and tried at the definition. The found set covers it only if such calls have a record too.

## 3. What was not attacked

- Optimization flags, C++26, targets other than x86_64 Linux.
- Implicit calls other than operators: range-based `for`, structured bindings, `co_await`, `operator new`, and constructors in list-initialization, also with `std::initializer_list`.
- Member calls `x.m()` with an object; only static members were used. Surrogate calls of a function object.
- An overload set or a braced list as the argument; default arguments of a function; variadic templates; class template argument deduction.
- A candidate from a module or a precompiled header.
- Whether a compiler looks up a name in a dropped candidate without completing a class. The witnesses see completions only.

## 4. How it was run

g++ 13.3.0, 14.2.0 and 16.1.0; clang 19.1.7 and 22.1.8; kiln 1.4.0, main 301d44dbb, with `-fclang-compat=19` and `=22`. Flags: `-std=c++17`, `c++20`, `c++23` (`c++2b` for g++ 13) and `-S`. Rows with a constraint or `<=>` were run in C++20 and C++23 only. The check of the selected function was run in C++20; the two using-declaration rows are ambiguous in g++ 16.1, in every other row the fallback is selected. 418 programs ask, 284 are must-fire twins, 205 check the selection.

## Appendix. The programs

Every program is prelude + row + question. `e` stands for `dv<acme::E>()` and `o` for `dv<O>()`. The plain form is shown; in the template form the call stands in `template <class T, class S> struct R { using Z = decltype(...); };` with `dv<T>()` and `dv<S>()`, and `R<acme::E, O>::Z` is asked for.

```cpp
struct X { }; struct O { }; struct Bs { };
struct Tag { }; constexpr int flag(Tag);
struct I7 { char c[7]; }; struct I50 { char c[50]; };
namespace acme { struct E { }; }
template <class T> T &dv();
template <class T, bool> struct Fs { using type = T; };
struct Any { template <class T> Any(T &); };
template <class T> struct Bt { };
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = sizeof(T) != 99;   // in rows with a constraint
// witness 1: a friend that makes flag(Tag{}) a constant
template <class T> struct K : Bt<T> { friend constexpr int flag(Tag) { return 1; } K(); /* constructor of the row, if any */ using type = int; };
// witness 2, in a program of its own: 'HIT' is reported when K<X> is completed
template <class T> struct K : Bt<T> { static_assert(sizeof(T) == 77, "HIT"); K(); /* the same */ using type = int; };
// ... the row ...
int seen[__builtin_constant_p(flag(Tag{})) ? 50 : 7];   // witness 1 only: 50 is yes, 7 is no
```


### 1 not viable by conversion

```cpp
// parameter const K<X> &
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parameter K<X>
I7 touch(...);
namespace acme { I50 touch(K<X>); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parameter K<X> &&
I7 touch(...);
namespace acme { I50 touch(K<X> &&); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parameter K<X> &
I7 touch(...);
namespace acme { I50 touch(K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parameter K<X> *
I7 touch(...);
namespace acme { I50 touch(K<X> *); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parameter K<X> *const &
I7 touch(...);
namespace acme { I50 touch(K<X> *const &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parameter int (&)(K<X>)
I7 touch(...);
namespace acme { I50 touch(int (&)(K<X>)); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// first parameter does not fit, second is const K<X> &
I7 touch(...);
namespace acme { I50 touch(Bs *, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(E &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// first parameter is const K<X> &, second does not fit
I7 touch(...);
namespace acme { I50 touch(const K<X> &, Bs *); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// deleted function, const K<X> &
I7 touch(...);
namespace acme { I50 touch(const K<X> &) = delete; }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// explicit constructor K(acme::E &), const K<X> &   [K has: explicit K(acme::E &);]
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// explicit constructor K(acme::E &), by value   [K has: explicit K(acme::E &);]
I7 touch(...);
namespace acme { I50 touch(K<X>); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// found by ordinary lookup, const K<X> &
I7 touch(...);
I50 touch(const K<X> &);
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// hidden friend of the argument class, const K<X> &
I7 touch(...);
namespace n { struct H { friend I50 touch(const K<X> &); }; }
using Z = decltype(touch(dv<n::H>()));
```

### 2 number of arguments

```cpp
// too few arguments, const K<X> &
I7 touch(...);
namespace acme { I50 touch(const K<X> &, int); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &, int = 0); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// too many arguments, const K<X> &
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), 1));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &, int); }
using Z = decltype(touch(dv<acme::E>(), 1));
```
```cpp
// too few arguments, K<X>
I7 touch(...);
namespace acme { I50 touch(K<X>, int); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(K<X>, int = 0); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// too many arguments, K<X>
I7 touch(...);
namespace acme { I50 touch(K<X>); }
using Z = decltype(touch(dv<acme::E>(), 1));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(K<X>, int); }
using Z = decltype(touch(dv<acme::E>(), 1));
```
```cpp
// too few arguments, template, K in the return type
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &, int); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &, int = 0); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// too many arguments, template, K in the return type
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>(), 1));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &, int); }
using Z = decltype(touch(dv<acme::E>(), 1));
```
```cpp
// too few arguments, template, non-dependent const K<X> &
I7 touch(...);
namespace acme { template <class U> I50 touch(U &, const K<X> &, int); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> I50 touch(U &, const K<X> &, int = 0); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// too few arguments, deduction of Bt<U> * from K<X> *
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U> I50 touch(Bt<U> *, int);
using Z = decltype((touch)(dv<K<X> *>()));
// must-fire twin
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U> I50 touch(Bt<U> *, int = 0);
using Z = decltype((touch)(dv<K<X> *>()));
```
```cpp
// too many arguments, deduction of Bt<U> * from K<X> *
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U> I50 touch(Bt<U> *);
using Z = decltype((touch)(dv<K<X> *>(), dv<acme::E>()));
// must-fire twin
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U> I50 touch(Bt<U> *, Any);
using Z = decltype((touch)(dv<K<X> *>(), dv<acme::E>()));
```
```cpp
// deleted, too few arguments
I7 touch(...);
namespace acme { I50 touch(const K<X> &, int) = delete; }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &, int = 0) = delete; }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// unary operator, the candidate is binary
I7 operator-(Any);
namespace acme { I50 operator-(const K<X> &, const O &); }
using Z = decltype(-dv<acme::E>());
// must-fire twin
I7 operator-(Any);
namespace acme { I50 operator-(const K<X> &); }
using Z = decltype(-dv<acme::E>());
```

### 3 explicit template arguments

```cpp
// not a template
template <class...> I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
// must-fire twin
template <class...> I7 touch(...);
namespace acme { template <class> I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
```
```cpp
// a type for a non-type parameter
template <class...> I7 touch(...);
namespace acme { template <int> I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
// must-fire twin
template <class...> I7 touch(...);
namespace acme { template <class> I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
```
```cpp
// one argument too many
template <class...> I7 touch(...);
namespace acme { template <class> I50 touch(const K<X> &); }
using Z = decltype(touch<int, int>(dv<acme::E>()));
// must-fire twin
template <class...> I7 touch(...);
namespace acme { template <class> I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
```
```cpp
// a later parameter cannot be deduced
template <class...> I7 touch(...);
namespace acme { template <class, class> I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
// must-fire twin
template <class...> I7 touch(...);
namespace acme { template <class> I50 touch(const K<X> &); }
using Z = decltype(touch<int>(dv<acme::E>()));
```
```cpp
// substitution of the explicit argument fails, K<A> before the failure
template <class...> I7 touch(...);
namespace acme { template <class A, int = sizeof(K<A>), class = typename A::nope> I50 touch(...); }
using Z = decltype(touch<X>(dv<acme::E>()));
```
```cpp
// substitution of the explicit argument fails, K<A> after the failure
template <class...> I7 touch(...);
namespace acme { template <class A, class = typename A::nope, int = sizeof(K<A>)> I50 touch(...); }
using Z = decltype(touch<X>(dv<acme::E>()));
// must-fire twin
template <class...> I7 touch(...);
namespace acme { template <class A, int = sizeof(K<A>)> I50 touch(A *, ...);
template <class A, int = sizeof(K<A>)> I50 touch(E &); }
using Z = decltype(touch<X>(dv<acme::E>()));
```

### 4 deduction or substitution fails

```cpp
// deduction fails before the non-dependent const K<X> &
I7 touch(...);
namespace acme { template <class U> I50 touch(U *, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// deduction fails after the non-dependent const K<X> &
I7 touch(...);
namespace acme { template <class U> I50 touch(const K<X> &, U *); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> I50 touch(const K<X> &, U &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// a template parameter is in no function parameter
I7 touch(...);
namespace acme { template <class U, class V> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// deduction fails before Bt<U> * meets K<X> *
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U, class V> I50 touch(V *, Bt<U> *);
using Z = decltype((touch)(dv<acme::E>(), dv<K<X> *>()));
// must-fire twin
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U, class V> I50 touch(V &, Bt<U> *);
using Z = decltype((touch)(dv<acme::E>(), dv<K<X> *>()));
```
```cpp
// Bt<U> * meets K<X> *, then deduction fails
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U, class V> I50 touch(Bt<U> *, V *);
using Z = decltype((touch)(dv<K<X> *>(), dv<acme::E>()));
// must-fire twin
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);
template <class U, class V> I50 touch(Bt<U> *, V &);
using Z = decltype((touch)(dv<K<X> *>(), dv<acme::E>()));
```
```cpp
// substitution fails before K<U>
I7 touch(...);
namespace acme { template <class U, class = typename U::nope, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, class = U, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// K<U> before the substitution fails
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>), class = typename U::nope> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// substitution fails, non-dependent const K<X> &
I7 touch(...);
namespace acme { template <class U, class = typename U::nope> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, class = U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// non-dependent parameter does not fit, K<U> in the return type
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &, Bs *); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &, E &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// non-dependent parameter does not fit, K<U> in a default template argument
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &, Bs *); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &, E &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// dependent parameter does not fit, K<U> in the return type
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &, typename Fs<Bs *, (sizeof(U) > 0)>::type); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```

### 5 constraint fails

```cpp
// non-dependent const K<X> &, leading clause
I7 touch(...);
namespace acme { template <class U> requires No<U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> requires Yes<U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// non-dependent const K<X> &, trailing clause
I7 touch(...);
namespace acme { template <class U> I50 touch(U &, const K<X> &) requires No<U>; }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> I50 touch(U &, const K<X> &) requires Yes<U>; }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// non-dependent const K<X> &, type-constraint
I7 touch(...);
namespace acme { template <No U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <Yes U> I50 touch(U &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// dependent parameter const K<U> &, not deduced
I7 touch(...);
namespace acme { template <class U> requires No<U> I50 touch(U &, const typename Fs<K<U>, true>::type &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> requires Yes<U> I50 touch(U &, const typename Fs<K<U>, true>::type &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// K<U> in the return type
I7 touch(...);
namespace acme { template <class U> requires No<U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> requires Yes<U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// K<U> in a default template argument
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> requires No<U> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> requires Yes<U> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// K<U> in the constraint that fails
I7 touch(...);
namespace acme { template <class U> requires (sizeof(K<U>) == 99) I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// K<U> in a constraint after the one that fails
I7 touch(...);
namespace acme { template <class U> requires No<U> && (sizeof(K<U>) > 0) I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> requires Yes<U> && (sizeof(K<U>) > 0) I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// friend that is not a template, const K<X> &
I7 touch(...);
namespace n { template <class T> struct H { friend I50 touch(H &, const K<X> &) requires No<T> { return {}; } }; }
using Z = decltype(touch(dv<n::H<O>>(), dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace n { template <class T> struct H { friend I50 touch(H &, const K<X> &) requires Yes<T> { return {}; } }; }
using Z = decltype(touch(dv<n::H<O>>(), dv<acme::E>()));
```
```cpp
// too few arguments, K<U> in the constraint
I7 touch(...);
namespace acme { template <class U> requires (sizeof(K<U>) > 0) I50 touch(U &, int); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> requires (sizeof(K<U>) > 0) I50 touch(U &, int = 0); }
using Z = decltype(touch(dv<acme::E>()));
```

### 6 a better candidate exists

```cpp
// const K<X> &; exact function declared first
namespace acme { I7 touch(acme::E &); I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> &; exact function declared last
namespace acme { I50 touch(const K<X> &); I7 touch(acme::E &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> &; exact function by ordinary lookup
I7 touch(acme::E &);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> &, viable; exact function declared first   [K has: K(acme::E &);]
namespace acme { I7 touch(acme::E &); I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> &, viable; exact function declared last   [K has: K(acme::E &);]
namespace acme { I50 touch(const K<X> &); I7 touch(acme::E &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> &, viable; exact function by ordinary lookup   [K has: K(acme::E &);]
I7 touch(acme::E &);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, K<U> in the return type; exact function declared first
namespace acme { I7 touch(acme::E &); template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, K<U> in the return type; exact function declared last
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); I7 touch(acme::E &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, K<U> in the return type; exact function by ordinary lookup
I7 touch(acme::E &);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, K<U> in a default template argument; exact function declared first
namespace acme { I7 touch(acme::E &); template <class U, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, K<U> in a default template argument; exact function declared last
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &); I7 touch(acme::E &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, K<U> in a default template argument; exact function by ordinary lookup
I7 touch(acme::E &);
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U, int = sizeof(K<U>)> I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template that would also be exact, const U &, K<U> in the return type; exact function declared first
namespace acme { I7 touch(acme::E &); template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template that would also be exact, const U &, K<U> in the return type; exact function declared last
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); I7 touch(acme::E &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template that would also be exact, const U &, K<U> in the return type; exact function by ordinary lookup
I7 touch(acme::E &);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> &; the exact one is a template
namespace acme { template <class U> I7 touch(U &); I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// deleted const K<X> &, viable; exact function   [K has: K(acme::E &);]
namespace acme { I7 touch(acme::E &); I50 touch(const K<X> &) = delete; }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// template, constraint K<U>; exact function
namespace acme { I7 touch(acme::E &); template <class U> requires (sizeof(K<U>) > 0) I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { template <class U> requires (sizeof(K<U>) > 0) I50 touch(U &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// const K<X> & beside a function exact in two arguments
namespace acme { I7 touch(E &, E &); I50 touch(E &, const K<X> &); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```

### 7 operators

```cpp
// e == o, candidate (const K<X> &, const O &)
I7 operator==(Any, Any);
namespace acme { I50 operator==(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() == dv<O>());
```
```cpp
// e == o, candidate (const O &, const K<X> &): only the reversed form can fit
I7 operator==(Any, Any);
namespace acme { I50 operator==(const O &, const K<X> &); }
using Z = decltype(dv<acme::E>() == dv<O>());
// must-fire twin
I7 operator==(Any, Any);
namespace acme { I50 operator==(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() == dv<O>());
```
```cpp
// e != o, candidate operator==(const K<X> &, const O &)
I7 operator!=(Any, Any);
namespace acme { bool operator==(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() != dv<O>());
// must-fire twin
I7 operator!=(Any, Any);
namespace acme { bool operator!=(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() != dv<O>());
```
```cpp
// e != o, candidate operator==(const O &, const K<X> &)
I7 operator!=(Any, Any);
namespace acme { bool operator==(const O &, const K<X> &); }
using Z = decltype(dv<acme::E>() != dv<O>());
// must-fire twin
I7 operator!=(Any, Any);
namespace acme { bool operator!=(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() != dv<O>());
```
```cpp
// e != o, operator== and operator!= both with (const O &, const K<X> &)
I7 operator!=(Any, Any);
namespace acme { bool operator==(const O &, const K<X> &); bool operator!=(const O &, const K<X> &); }
using Z = decltype(dv<acme::E>() != dv<O>());
// must-fire twin
I7 operator!=(Any, Any);
namespace acme { bool operator!=(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() != dv<O>());
```
```cpp
// e < o, candidate operator<=>(const K<X> &, const O &)
I7 operator<(Any, Any);
namespace acme { int operator<=>(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() < dv<O>());
// must-fire twin
I7 operator<(Any, Any);
namespace acme { bool operator<(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() < dv<O>());
```
```cpp
// e < o, candidate operator<=>(const O &, const K<X> &)
I7 operator<(Any, Any);
namespace acme { int operator<=>(const O &, const K<X> &); }
using Z = decltype(dv<acme::E>() < dv<O>());
// must-fire twin
I7 operator<(Any, Any);
namespace acme { bool operator<(const K<X> &, const O &); }
using Z = decltype(dv<acme::E>() < dv<O>());
```

### 8 hidden or not found

```cpp
// hidden by a function of an inner namespace
namespace outer {
I50 touch(const K<X> &);
namespace inner {
I7 touch(...);

using Z = decltype(touch(dv<O>()));
} }
// must-fire twin
namespace outer {
I50 touch(const K<X> &);
namespace inner {
I7 touch(...);
using outer::touch;
using Z = decltype(touch(dv<O>()));
} }
```
```cpp
// hidden by a using-declaration of an inner namespace
namespace o2 { I7 touch(...); }
namespace outer {
I50 touch(const K<X> &);
namespace inner {
using o2::touch;
using Z = decltype(touch(dv<O>()));
} }
// must-fire twin
namespace o2 { I7 touch(...); }
namespace outer {
I50 touch(const K<X> &);
namespace inner {
using o2::touch; using outer::touch;
using Z = decltype(touch(dv<O>()));
} }
```
```cpp
// member of a base class, hidden by the name in the derived class
struct B { static I50 touch(const K<X> &); };
struct D : B {  static I7 touch(...); using Z = decltype(touch(dv<O>())); };
// must-fire twin
struct B { static I50 touch(const K<X> &); };
struct D : B { using B::touch; static I7 touch(...); using Z = decltype(touch(dv<O>())); };
```
```cpp
// member found, so no argument-dependent lookup
namespace acme { I50 touch(const K<X> &); }
struct D { static I7 touch(...); using Z = decltype(touch(dv<acme::E>())); };
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// function object found, so no argument-dependent lookup
namespace acme { I50 touch(const K<X> &); }
struct Fo { I7 operator()(acme::E &); };
extern Fo touch;
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// parenthesized name, so no argument-dependent lookup
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype((touch)(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// qualified name
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(::touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// using-declaration, hidden by a member template with the same parameters and another return type
struct B { template <class U> static typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); };
struct D : B { using B::touch; template <class U> static I7 touch(U &); using Z = decltype(touch(dv<O>())); };
// must-fire twin
struct B { template <class U> static typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(U &); };
struct D : B { using B::touch; static I7 touch(...); using Z = decltype(touch(dv<O>())); };
```
```cpp
// using-declaration, member template with the same parameters, K<U> in a default template argument
struct B { template <class U, int = sizeof(K<U>)> static I50 touch(U &); };
struct D : B { using B::touch; template <class U, int = 0> static I7 touch(U &); using Z = decltype(touch(dv<O>())); };
// must-fire twin
struct B { template <class U, int = sizeof(K<U>)> static I50 touch(U &); };
struct D : B { using B::touch; static I7 touch(...); using Z = decltype(touch(dv<O>())); };
```
```cpp
// namespace that is not associated
I7 touch(...);
namespace other { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// friend of a class that is not associated
I7 touch(...);
namespace acme { struct E2 { friend I50 touch(const K<X> &); }; }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
namespace acme { struct E2 { friend I50 touch(const K<X> &); }; I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// declared after the call
I7 touch(...);
using Z = decltype(touch(dv<acme::E>()));
namespace acme { I50 touch(const K<X> &); }
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// declared between the template and its instantiation, in an associated namespace
I7 touch(...);
template <class T, class S> struct R { using Z0 = decltype(touch(dv<T>())); };
namespace acme { I50 touch(const K<X> &); }
using Z0 = typename R<acme::E, O>::Z0;
using Z = decltype(0);
```
```cpp
// declared between the template and its instantiation, global namespace
I7 touch(...);
template <class T, class S> struct R { using Z0 = decltype(touch(dv<T>())); };
I50 touch(const K<X> &);
using Z0 = typename R<acme::E, O>::Z0;
using Z = decltype(0);
// must-fire twin
I7 touch(...);
I50 touch(const K<X> &);
template <class T, class S> struct R { using Z0 = decltype(touch(dv<T>())); };
using Z0 = typename R<acme::E, O>::Z0;
using Z = decltype(0);
```

### 9 completed by something else

```cpp
// the lookup itself: K<X> is an associated class, no candidate names it
I7 touch(...);
template <class T> struct W { };
using Z = decltype(touch(dv<W<K<X>>>()));
```
```cpp
// constructor template of the parameter class
I7 touch(...);
struct Pc { template <class U, int = sizeof(K<U>)> Pc(U &); };
namespace acme { I50 touch(Pc, Bs *); }
using Z = decltype(touch(dv<acme::E>(), dv<acme::E>()));
```
```cpp
// the same, but too few arguments for touch
I7 touch(...);
struct Pc { template <class U, int = sizeof(K<U>)> Pc(U &); };
namespace acme { I50 touch(Pc, int); }
using Z = decltype(touch(dv<acme::E>()));
// must-fire twin
I7 touch(...);
struct Pc { template <class U, int = sizeof(K<U>)> Pc(U &); };
namespace acme { I50 touch(Pc, int = 0); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// constructor Pc(const K<X> &) of the parameter class
I7 touch(...);
struct Pc { Pc(const K<X> &); };
namespace acme { I50 touch(Pc); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// conversion function template of the argument, parameter Bs
I7 touch(...);
namespace n { struct H { template <class U, int = sizeof(K<U>)> operator U(); }; }
I50 touch(Bs, Bs *);
using Z = decltype(touch(dv<n::H>(), dv<acme::E>()));
```
```cpp
// conversion function of the argument to K<X> &, parameter const Bs &
I7 touch(...);
namespace n { struct H { operator K<X> &(); }; }
I50 touch(const Bs &);
using Z = decltype(touch(dv<n::H>()));
```
```cpp
// explicit conversion function of the argument to K<X> &, parameter const Bs &
I7 touch(...);
namespace n { struct H { explicit operator K<X> &(); }; }
I50 touch(const Bs &);
using Z = decltype(touch(dv<n::H>()));
```
```cpp
// K<X>() without a parameter in the return type, template not found
I7 touch(...);
namespace other { template <class U> auto touch(U &) -> decltype(K<X>(), typename U::nope()); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// K<X>() without a parameter in the return type, template found
I7 touch(...);
namespace acme { template <class U> auto touch(U &) -> decltype(K<X>(), typename U::nope()); }
using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// no candidate but the fallback
I7 touch(...);

using Z = decltype(touch(dv<acme::E>()));
```
```cpp
// friend of a class that the lookup itself completes
I7 touch(...);
namespace n { template <class T> struct W2 { friend I50 touch(const K<X> &); }; }
using Z = decltype(touch(dv<n::W2<O> *>()));
```
```cpp
// call without a parameter in a template that is only defined
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
template <class T> void f() { using Z1 = decltype(touch(dv<acme::E>())); }
using Z = decltype(0);
```
```cpp
// dependent call in a class template that is only defined
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
template <class T> struct R { using Z1 = decltype(touch(dv<T>())); };
using Z = decltype(0);
// must-fire twin
I7 touch(...);
namespace acme { I50 touch(const K<X> &); }
template <class T> struct R { using Z1 = decltype(touch(dv<T>())); };
using Z2 = R<acme::E>::Z1;
using Z = decltype(0);
```
```cpp
// no candidate but the fallbacks of the Bt<U> * rows, one argument
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);

using Z = decltype((touch)(dv<K<X> *>()));
```
```cpp
// no candidate but the fallbacks of the Bt<U> * rows, two arguments
I7 touch(const void *);
I7 touch(const void *, Any);
I7 touch(Any, const void *);

using Z = decltype((touch)(dv<K<X> *>(), dv<acme::E>()));
```
```cpp
// operator, no candidate but the fallback
I7 operator==(Any, Any);

using Z = decltype(dv<acme::E>() == dv<O>());
```

### 6 a better candidate exists

```cpp
// template const U &, K<U> in the return type; function const E &
namespace acme { I7 touch(const E &); template <class U> typename Fs<I50, (sizeof(K<U>) > 0)>::type touch(const U &); }
using Z = decltype(touch(dv<acme::E>()));
```
