# Local classes in a discarded statement (for WP-5982)

Tried in WP-5852 and taken back by its commit 1934e550d8927c42610fa6ac18b95570823e1154.

## What the cure did
A name in a member function of a local class written in a discarded statement was treated as
discarded too, as clang does: `Sema::in_discarded_statement()` was also true for
`f.in_discarded_class` (saved and restored around variable initializers; off inside a written
initializer at level 19). `act_on_return` still looked at `f.discarded` only, so that return types
are deduced. Files: `b2ede44aa.patch` (the commit), `order-run-final.cpp` (its order test with the
later `new B<Id<21> >` change), `codegen-cure.patch` and `discarded-local-class-leaves-ir.cpp`
(unfinished: never built or run, see 2).
Gain: 2,300 local-class programs at three settings: 760 answers changed, all inside discarded
statements, 646 to clang's; the 33 orders below agreed with clang.

## What broke (each: main links and is right)
1. **The class leaves through a friend.** What its member names is an undefined reference.
   clang 22, clang 19, GCC 14 and 16.1 fail too.
   ```
   int start(int); template <int I> struct X { static int m; }; template <int I> int X<I>::m = start(I);
   struct Tag {}; template <class T> struct Inj { friend auto get(Tag) { return T{}; } }; auto get(Tag);
   inline int t() { if constexpr (false) { struct Q { int operator()(int) { return X<1>::m; } }; Inj<Q> i; } return 0; }
   int main() { return get(Tag())(1) - 1; }
   ```
2. **Silent 0.** The same with a variable template, `template <int I> int v = start(I);` and
   `return v<1>;`: it links and reads 0, `start` is never called. The IR has
   `@_Z1vILi1EE = linkonce_odr global i32 0`, clang has `external global`. Also `inline` and
   `thread_local` ones, class type (`sv<1>.n`), arrays, partial specializations and member
   templates (`X<1>::sm<int>`). Static data members of class templates are right.
   Reason: `kiln_codegen/src/module.rs` (`emit_global_var`, `instantiated_var_def`) takes a variable
   template specialization for a definition even when nothing instantiated its initializer.
   `codegen-cure.patch` tells it by the missing initializer. It does not see a pattern
   without an initializer of non-class type (`template <class U> U uu;` as int): that stays zero
   storage. An exact answer needs Sema to say which were instantiated.
3. **Named module, no friend, a valid program.** `Q::f` is not implicitly inline in a module, so the
   module unit emits it, and `X@M<1>::m` is undefined. clang 22, 19 and GCC 16.1 fail too.
   ```
   export module M; extern "C" int start(int);
   export template <int I> struct X { static int m; }; template <int I> int X<I>::m = start(I);
   export inline int t() { if constexpr (false) { struct Q { int f() { return X<1>::m; } }; } return 0; }
   ```
   Importer: `import M;` and `int main() { return t(); }`. If `t` is not inline it links.

So a cure must keep a definition for whatever an emitted member function names (hold back the START
ORDER, not the use), or not emit such a function.

## Orders left (33 of 4,896 order programs: main has clang's order, WP-5852 not)
The programs and their levels: `orders/`. 21 of the original 3,132 (20 at level 22, 1 at 19); 12 more pair
a generic lambda (`lamg`, `lamgg`, `locg`) with the local class. Tests
(xfail): `tests/conformance/temp.inst/discarded-local-class-order-run.cpp`, `-order-cxx20-run.cpp`,
`-order-noexcept-run.cpp`. The standard leaves the order open ([basic.start.dynamic]/1).
Also open, a fault of main: `int i = g<1>();` as a default member initializer of such a class is an
undefined reference at main and here (GCC too); clang 22 and 19 link and print 1.
