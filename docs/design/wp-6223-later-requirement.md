# WP-6223 Why `later-requirement` is not given

A substitution key lists the places that kiln skipped, each with a reason
(spec/ast.md §18.14.15). The check of a requires-expression stops at the first
requirement that fails, and the places in the requirements behind it read
`unknown`. The reserved reason `later-requirement` was meant to say more: that
no supported compiler (g++ 13, 14 and 16.1, clang 19 and 22) substitutes or
evaluates the place for the key. This page keeps the rule that was tried, what
broke it, and what it would have been worth. No place has the reason.

## What the claim needs

1. *Every compiler stops at the failure.* The kind of a failure does not say
   so: `sizeof(T[0])` is valid for g++ and not for clang and kiln when `T` is
   a class, so a candidate or a partial specialization that needs it exists
   for g++ alone.
2. *No compiler comes to the place in another way.* What depends on no
   template parameter is instantiated when the definition is read, before any
   requirement is checked.

## The closed lists

**The failure**, as it was implemented, is one of two:

- A name that is not found (`T::n`, `typename T::n`, `t.n`, also as an
  operand) in one of these types:
  - an arithmetic type or another built-in type, a pointer, a member pointer,
    an array of known bound or a function type. `_Complex float`, `int[]` and
    a vector type were not on the list;
  - an enumeration that is neither formed from a template nor declared inside
    one;
  - an ordinary class: complete, no closure type, neither formed from a
    template nor declared inside one, without a using-enum-declaration, and
    with bases of the same kind only.
- A comparison (`== != < > <= >= <=>`) of a number with a pointer, member
  pointer, `nullptr_t`, array or function, when both operands are parameters
  of the requires-expression.

The type of such a parameter is written from a template type parameter or a
built-in type with only cv, `&`, `&&` and `*` around it. It can go through a
typedef, through an alias template with one parameter that only names such a
type, through `remove_reference`, `remove_const`, `remove_volatile`,
`remove_cv` or `remove_cvref` of namespace `std`, which a program may not
specialize, and through the built-in forms of these (`__remove_cvref`).

**Everything behind the failure**, as it was implemented, had only to depend on
a template parameter, except for literals; a lambda or a fold there took the
word away. The programs below show that this is not enough. The answer to them
is a second closed list, which was never implemented. By it everything up to
the end of the requires-expression is made of:

- the parameters of the requires-expression;
- the template type parameters as plain names: `T`, `T::x`, `typename T::x`;
- built-in and overloaded operators, member access and member calls on them;
- unqualified calls whose arguments are such expressions;
- literals as operands, not as template arguments.

There is no template-id of any kind (class, variable or alias template,
concept-id, the constraint behind `->`, a nested requirement that names a
concept), no trait, no cast to a type other than `T` or a built-in type, no
`sizeof`, `new` or `noexcept` of anything but such an expression, no lambda, no
fold and no nested requires-expression.

## Programs that broke the rule

Each is put between these lines. A compiler that instantiates the
specialization of `Inj` for the later requirement rejects the program with
"REACHED". All were compiled as C++20 and C++23, with the same result.

```cpp
struct Tag {}; constexpr int flag(Tag);
template <class T> struct Inj { friend constexpr int flag(Tag) { return 1; } static constexpr int v = 1; };
struct P {};
// the program
template <class T, int N = flag(T{})> constexpr int val(int) { return 50; }
template <class T> constexpr int val(...) { return 7; }
static_assert(val<Tag>(0) == 7, "REACHED");
```

These four had the word `later-requirement` from the rule as it was
implemented:

1. A default template argument that needs only another default. Reached by
   all five compilers.
   ```cpp
   template <class T, class U = int, int N = Inj<U>::v> struct H {};
   template <class T> concept C = requires { T::nope; sizeof(H<T>); }; bool x = C<P>;
   ```
2. A literal for a template parameter of class type. The conversion happens
   when the definition is read. Reached by all five compilers.
   ```cpp
   struct L { int i; template <class U> constexpr L(U) : i(Inj<U>::v) {} }; template <class T, L c> struct H {};
   template <class T> concept C = requires { T::nope; sizeof(H<T, 5>); }; bool x = C<P>;
   ```
3. An argument that names the parameter and does not depend on it for g++,
   where a concept-id has type `bool`. Reached by g++ 13, 14 and 16.1, not by clang.
   ```cpp
   template <class T> concept Yes = true;
   template <class T> concept C = requires { T::nope; sizeof(Inj<decltype(Yes<T>)>); }; bool x = C<P>;
   ```
4. An enumeration declared in a closure that a specialization chooses. For
   g++ the partial specialization matches, `nope` exists, and the check goes
   on. Reached by g++ 13, 14 and 16.1, not by clang. The enumeration stands in
   the initializer of a variable template, which the rule did not take for
   "inside a template". What this program asks for is a condition on the scope,
   which was not implemented: a class or enumeration is declared at namespace
   scope or in an ordinary class at namespace scope.
   ```cpp
   template <class T> concept Z = requires { sizeof(T[0]); };
   template <class T> constexpr auto vt = [] { enum class En { a }; return En::a; }();
   template <Z T> constexpr auto vt<T> = [] { enum class En { nope }; return En::nope; }();
   template <class X, class T> concept C = requires { T::nope; sizeof(Inj<X>); }; bool x = C<P, __remove_cv(decltype(vt<P>))>;
   ```

The second list excludes the first three programs, and the condition on the
scope excludes the fourth. The second list has a hole of the same kind. "The
parameters of the requires-expression" lets in a parameter whose type does not
depend on anything:

5. A call that depends on nothing. Reached by all five compilers.
   ```cpp
   template <class U> auto h(U &&) { return Inj<U>(); }
   template <class T> concept C = requires (T t, int i) { T::nope; h(i); }; bool x = C<P>;
   ```

   `h(sizeof(t))` is reached the same way. So every expression except a literal
   operand would have to be type-dependent, and `sizeof`, `new`,
   `noexcept(...)`, casts to built-in types, `?:` and the comma leave the list.

## A constraint behind `->`

`<concepts>` of libstdc++ writes its comparisons as
`{ t == u } -> __boolean_testable;`. Under the second list no such place has
the word. One form looked safe: `{ e } -> C` with the bare name of a concept
`C` that has one template parameter, a type, no pack and no default, and `e` on
the list and type-dependent. The constraint is then `C<decltype((e))>`:
nothing else is written, and no default is filled in.

Programs of the shape above on the five compilers, C++20 and C++23, all behind
`T::nope`:

| Programs | Result |
|---|---|
| 41 expressions, each as `{ e } -> B`, as `h(e)` and as `h(h(e))` with a function template `h` | not reached, except in the next row |
| `h(!t)` and `h(h(!t))` with a parameter `T *t` | reached by clang 19 and 22, for which `!t` is a `bool` |
| `{ i } -> B` with a parameter `int i` | reached by clang 19 and 22 |
| `B` with a qualified name, through a namespace alias or a using-declaration; with `noexcept` before the `->` | not reached |
| `Inj<int *>` in the body of the concept `B` itself | reached by all five, and equally when no requirement uses `B`: it is instantiated at the definition of `B` |
| a default argument in the head of `B` that depends on nothing (`U = char[Inj<int>::v]`) | reached by all five, and equally when no requirement uses `B` |

## What it would have been worth

Requires-expressions in the constraint keys of libstdc++ 13 that failed with
other requirements behind the failure. In each of the first two rows every key
has three such places.

| Headers | Failure | Level 22 | Level 19 |
|---|---|---|---|
| `vector`, `memory`, `functional`, `algorithm`, `iterator`, `iostream`, one unit each, gnu++20 and gnu++23 | a number compared with a pointer, `__weakly_eq_cmp_with` (`concepts:294`) | 0 keys | 30 keys, 5 different |
| all standard headers in one unit, gnu++20 or gnu++23 | the same | 8 keys | 12 keys |
| the same unit | `typename T::x` not found | 3 keys | 3 keys |
| the same unit | `*t` on a type that is no pointer | 1 key | 1 key |
| the same unit, gnu++23 only | a call of an object without a viable operator | 0 keys | 1 key |

All comparisons need the form `{ e } -> C`. Without it, one key of the unit
with all headers keeps the word: `__iter_with_nested_types`
(`bits/iterator_concepts.h`).
Most failures have nothing behind them, so the reason could not apply: 46
requires-expressions at level 22 in gnu++20 and 55 in gnu++23 (no viable
function, a nested type that is not found, an ambiguous call and others).

In these headers the reason would have changed no count and no certificate: the
places count, and the key reads `cert=0`, with either reason.
