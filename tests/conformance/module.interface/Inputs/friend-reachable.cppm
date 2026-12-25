export module frre;
export import :ipart;
import :part;
import "friend-reachable.h";

export namespace interface { struct E; E &make(); }
namespace interface { int g(E &); struct E { friend int g(E &); }; int g(E &) { return 1; } E e; E &make() { return e; } }

namespace ipart { int g(E &) { return 1; } E e; export E &make() { return e; } }
namespace part { int g(E &) { return 1; } E e; export E &make() { return e; } }
namespace header { E e; }
export header::E &make_header() { return header::e; }

export namespace nested { struct O { struct I; }; O::I &make(); }
namespace nested { int g(O::I &); struct O::I { friend int g(O::I &); }; int g(O::I &) { return 1; } O::I i; O::I &make() { return i; } }

export namespace base { struct D; D &make(); }
namespace base { struct E; int g(E &); struct E { friend int g(E &); }; int g(E &) { return 1; } struct D : E {}; D d; D &make() { return d; } }

export namespace argument { struct E; template <class T> struct B { T *p; }; B<E> &make(); }
namespace argument { int g(B<E> &); struct E { friend int g(B<E> &); }; int g(B<E> &) { return 1; } B<E> b; B<E> &make() { return b; } }

export namespace tmpl { template <class T> struct E; E<int> &make(); }
namespace tmpl { int g(E<int> &); template <class T> struct E { friend int g(E &); }; int g(E<int> &) { return 1; } E<int> e; E<int> &make() { return e; } }
