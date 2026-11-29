// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: inside a class
// template, a qualified friend class template's head and requires-clause are
// checked against the target when the enclosing class is instantiated, not
// while uninstantiated.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 61:31 error "requires clause differs in template redeclaration"
//@ diag: 111:11 note "in instantiation of template class 'TReq<int>' requested here"
//@ diag: 38:3 note "previous template declaration is here"
//@ diag: 65:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 112:11 note "in instantiation of template class 'TMem<int>' requested here"
//@ diag: 45:28 note "previous template declaration is here"
//@ diag: 69:15 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 113:14 note "in instantiation of template class 'TDepNT<long>' requested here"
//@ diag: 39:17 note "previous non-type template parameter with type 'int' is here"
//@ diag: 72:13 error "type constraint differs in template redeclaration"
//@ diag: 115:15 note "in instantiation of template class 'TDepCon<long>' requested here"
//@ diag: 40:13 note "previous template declaration is here"
//@ diag: 76:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 117:10 note "in instantiation of template class 'TNA<int>' requested here"
//@ diag: 38:19 note "previous template declaration is here"
//@ diag: 79:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 118:9 note "in instantiation of template class 'TM<int>' requested here"
//@ diag: 38:19 note "previous template declaration is here"
//@ diag: 82:17 error "template parameter has a different kind in template redeclaration"
//@ diag: 119:9 note "in instantiation of template class 'TE<int>' requested here"
//@ diag: 48:45 note "previous template declaration is here"
//@ diag: 85:29 error "template parameter has a different kind in template redeclaration"
//@ diag: 120:9 note "in instantiation of template class 'TA<int>' requested here"
//@ diag: 50:47 note "previous template declaration is here"
//@ diag: 97:19 error "template parameter has a different kind in template redeclaration"
//@ diag: 121:18 note "in instantiation of member class 'Curr<int>::Inner' requested here"
//@ diag: 95:19 note "previous template declaration is here"
template <class T> concept C = sizeof(T) == 4;
template <class T, class U> concept Same = __is_same(T, U);

namespace N {
  template <class U> class X;
  template <int N> class Y;
  template <Same<int> U> class Q;
}
namespace NA = N;
namespace M { using N::X; }

struct O { template <class U> struct In; };

template <class T> struct E { template <class U> struct In; };
template <> struct E<int> { template <class U> struct In; };

template <class T> struct A { template <class U> struct In; };

// Uninstantiated: must not diagnose.
template <class T> struct Uninst {
  template <int U> friend class N::X;
  template <class U> requires C<U> friend class N::X;
  template <int U> friend struct O::In;
};

// (c) requires-clause mismatch in class template, instantiated.
template <class T> struct TReq {
  template <class U> requires C<U> friend class N::X;
};
// (d) member class template of non-template class from class template.
template <class T> struct TMem {
  template <int U> friend struct O::In;
};
// Dependent non-type parameter type and type-constraint.
template <class T> struct TDepNT {
  template <T V> friend class N::Y;
};
template <class T> struct TDepCon {
  template <Same<T> U> friend class N::Q;
};
// Namespace alias, using-declaration, explicit and implicit specializations.
template <class T> struct TNA {
  template <int U> friend class NA::X;
};
template <class T> struct TM {
  template <int U> friend class M::X;
};
template <class T> struct TE {
  template <int U> friend struct E<int>::In;
};
template <class T> struct TA {
  template <> template <int U> friend struct A<int>::In;
};
// Current instantiation qualified member template (uninstantiated vs instantiated).
template <class T> struct CurrUninst {
  template <class U> struct In;
  struct Inner {
    template <int U> friend struct CurrUninst<T>::In;
  };
};
template <class T> struct Curr {
  template <class U> struct In;
  struct Inner {
    template <int U> friend struct Curr<T>::In;
  };
};
template <class T> struct CurrOk {
  template <class U> struct In;
  class Inner {
    template <class V> friend struct CurrOk<T>::In;
    int secret = 7;
  };
  template <class U> struct In {
    static int get(const Inner& i) { return i.secret; }
  };
};

TReq<int> r;
TMem<int> m;
TDepNT<long> dep_nt_bad;
TDepNT<int> dep_nt_ok;
TDepCon<long> dep_con_bad;
TDepCon<int> dep_con_ok;
TNA<int> tna;
TM<int> tm;
TE<int> te;
TA<int> ta;
Curr<int>::Inner ci;
int curr_ok_use(const CurrOk<int>::Inner& i) { return CurrOk<int>::In<int>::get(i); }
