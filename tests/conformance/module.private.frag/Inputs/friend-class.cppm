export module pvfr;

// The friend redeclares a function declared in the interface.
export namespace declared { struct E; E &make(); }
namespace declared { int g(E &); }

// The friend declaration introduces the function.
export namespace hidden { struct E; E &make(); }

export namespace nested { struct O { struct I; }; O::I &make(); }
namespace nested { int g(O::I &); }

export namespace base { struct D; D &make(); }

// `E` is associated as a template argument.
export namespace argument { struct E; template <class T> struct B { T *p; }; B<E> &make(); }
namespace argument { int g(B<E> &); }

// The definition of the class template is in the fragment.
export namespace tmpl { template <class T> struct E; E<int> &make(); }
export namespace tmpl_hidden { template <class T> struct E; E<int> &make(); }
namespace tmpl { int g(E<int> &); }

// Defined in the interface and only instantiated in the fragment: reachable.
export namespace inst { template <class T> struct E; E<int> &make(); template <class T> struct E { friend int g(E &) { return 1; } }; }

// [module.context]/3: an instantiation in the importer of a template of the
// interface has the interface up to the fragment in its context.
export template <class T> int call(T &t) { return g(t); }
export template <class T> concept Calls = requires(T &t) { g(t); };

export int inside();

module :private;

namespace declared { struct E { friend int g(E &); }; int g(E &) { return 1; } E e; E &make() { return e; } }
namespace hidden { struct E { friend int g(E &) { return 1; } }; E e; E &make() { return e; } }
namespace nested { struct O::I { friend int g(O::I &); }; int g(O::I &) { return 1; } O::I i; O::I &make() { return i; } }
namespace base { struct E { friend int g(E &) { return 1; } }; struct D : E {}; D d; D &make() { return d; } }
namespace argument { struct E { friend int g(B<E> &); }; int g(B<E> &) { return 1; } B<E> b; B<E> &make() { return b; } }
namespace tmpl { template <class T> struct E { friend int g(E &); }; int g(E<int> &) { return 1; } E<int> e; E<int> &make() { return e; } }
namespace tmpl_hidden { template <class T> struct E { friend int g(E &) { return 1; } }; E<int> e; E<int> &make() { return e; } }
namespace inst { E<int> e; E<int> &make() { return e; } }

int inside() {
  return g(declared::e) + g(hidden::e) + g(nested::i) + g(base::d) + g(argument::b) + g(tmpl::e) + g(tmpl_hidden::e) + g(inst::e);
}
