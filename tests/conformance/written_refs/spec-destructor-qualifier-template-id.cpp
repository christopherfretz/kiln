// The written-reference table (spec/ast.md §18.9.1), the qualifier of a
// destructor name that the object's class supplies, written with a template-id
// that is not dependent: `W<int>` after the `~` follows the first `W<int>`, not
// `N`. Each component still names its own part of the substituted qualifier:
// `N` is `S::N` and both `W` are `S::N::W`, one row for each name in each
// specialization and in each key (WP-6189). clang 19 does not look the
// qualifier up in the class.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ min-oracle: 22
//@ written-refs: spec-destructor-qualifier-template-id.refs
struct Z { struct In {}; };
namespace N {
template <class X> struct W { struct In {}; };
template <class X> struct C {};
template <class X> using D = C<char>;
template <class X> struct E {};
using P = W<int>;
namespace M { template <class X> struct W {}; }
}
template <class X> struct F { struct In {}; };
struct S : Z, Z::In, F<int>::In {
  struct N {
    template <class X> using W = Z;
    template <class X> using D = Z;
    using P = Z;
    struct M { template <class X> using W = Z; };
  };
  template <class X> using F = Z;
};
struct HC { struct N { template <class X> struct C {}; }; };
struct SC : HC::N::C<int>, HC {};
struct SG : N::E<int> { struct N { template <class X> using E = Z; }; };
struct ToS { S *operator->(); };

// The template-id last: an alias template and a class template of the class,
// and an alias template at the definition.
template <class T> void alias(T *t) { t->N::template W<int>::~W<int>(); }
template <class T> void cls(T *t) { t->N::template C<int>::~C<int>(); }
template <class T> void was_alias(T *t) { t->N::template D<int>::~D<int>(); }
// Another name after the `~`: a template-id and a plain name.
template <class T> void other(T *t) { t->N::template W<int>::~D<int>(); }
template <class T> void to_plain(T *t) { t->N::template W<int>::~P(); }
template <class T> void from_plain(T *t) { t->N::P::~W<int>(); }
// Three components, and the template-id in the middle.
template <class T> void three(T *t) { t->N::M::template W<int>::~W<int>(); }
template <class T> void middle(T *t) { t->N::template W<int>::In::~In(); }
// The template-id first: it is not looked up in the class, so no row.
template <class T> void first(T *t) { t->F<int>::In::~In(); }
// The other forms of the access.
template <class T> void dot(T &t) { t.N::template W<int>::~W<int>(); }
template <class T> void arrow(T t) { t->N::template W<int>::~W<int>(); }
// `::N` is not looked up in the class.
template <class T> void global(T *t) { t->::N::template E<int>::~E<int>(); }
// A dependent template-id: the name after the `~` follows `N`.
template <class T> void dependent(T *t) { t->N::template D<T>::~D<T>(); }
// The rows of a key: of an alias template, of a constraint that holds, and of
// a constraint and a partial specialization that fail after the name.
template <class T> using Alias =
    decltype(static_cast<T *>(nullptr)->N::template W<int>::~W<int>());
template <class T> concept Holds =
    requires(T *t) { t->N::template W<int>::~W<int>(); };
template <class T> concept Fails =
    requires(T *t) { t->N::M::template W<int>::~W<int>(); T::nope; };
template <class T, class = void> struct Part {};
template <class T> struct Part<
    T, decltype(static_cast<T *>(nullptr)->N::template W<int>::~W<int>(),
                (void)T::nope)> { static_assert(false); };

void f(S *s, SC *c, SG *g, ToS p) {
  alias(s);
  cls(c);
  was_alias(s);
  other(s);
  to_plain(s);
  from_plain(s);
  three(s);
  middle(s);
  first(s);
  dot(*s);
  arrow(p);
  global(g);
  dependent(s);
  using V = Alias<S>;
  Part<S> no_match;
  static_assert(Holds<S> && !Fails<S>);
}
