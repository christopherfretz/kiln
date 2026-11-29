// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: an unqualified
// friend class template naming a member class template of an enclosing class
// redeclares that member template, so its template-head and requires-clause
// must be equivalent (at the declaration outside a template, and at
// instantiation inside a class template).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 38:28 error "template parameter has a different kind in template redeclaration"
//@ diag: 37:19 note "previous template declaration is here"
//@ diag: 42:14 error "too many template parameters in template redeclaration"
//@ diag: 41:3 note "previous template declaration is here"
//@ diag: 46:42 error "requires clause differs in template redeclaration"
//@ diag: 45:3 note "previous template declaration is here"
//@ diag: 50:30 error "template type parameter conflicts with previous template type parameter pack"
//@ diag: 49:22 note "previous template type parameter pack declared here"
//@ diag: 54:29 error "template non-type parameter has a different type 'long' in template redeclaration"
//@ diag: 53:17 note "previous non-type template parameter with type 'int' is here"
//@ diag: 58:37 error "template parameter has a different kind in template template parameter redeclaration"
//@ diag: 57:28 note "previous template template parameter is here"
//@ diag: 62:24 error "type constraint differs in template redeclaration"
//@ diag: 61:13 note "previous template declaration is here"
//@ diag: 85:28 error "template parameter has a different kind in template redeclaration"
//@ diag: 118:12 note "in instantiation of member class 'TO<int>::S' requested here"
//@ diag: 84:19 note "previous template declaration is here"
//@ diag: 89:28 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 120:15 note "in instantiation of member class 'TDep<long>::S' requested here"
//@ diag: 88:15 note "previous non-type template parameter with type 'long' is here"
//@ diag: 104:17 error "template non-type parameter has a different type 'int' in template redeclaration"
//@ diag: 121:27 note "in instantiation of template class 'View<int>::iter_bad<true>' requested here"
//@ diag: 95:18 note "previous non-type template parameter with type 'bool' is here"
//@ diag: 114:19 error "template parameter has a different kind in template redeclaration"
//@ diag: 124:15 note "in instantiation of template class 'OInj::In<int>' requested here"
//@ diag: 113:19 note "previous template declaration is here"
template <class T> concept C = true;

struct O {
  template <class U> struct In;
  struct S { template <int U> friend struct In; };
};
struct O2 {
  template <class U> struct In;
  struct S { template <class U, class V> friend struct In; };
};
struct O3 {
  template <class U> struct In;
  struct S { template <class U> requires C<U> friend struct In; };
};
struct O4 {
  template <class... U> struct In;
  struct S { template <class U> friend struct In; };
};
struct O5 {
  template <int N> struct In;
  struct S { template <long N> friend struct In; };
};
struct O6 {
  template <template <class> class F> struct In;
  struct S { template <template <int> class F> friend struct In; };
};
struct O7 {
  template <C U> struct In;
  struct S { template <class U> friend struct In; };
};

// Matching-head control with a different parameter name (valid, grants access).
struct Ok {
  template <class U> struct In;
  class S {
    template <class V> friend struct In;
    int secret = 42;
  };
  template <class U> struct In {
    static int get(const S& s) { return s.secret; }
  };
};
int ok_use(const Ok::S& s) { return Ok::In<int>::get(s); }

// Inside a class template: diagnosed at instantiation, not when uninstantiated.
template <class T> struct TOUninst {
  template <class U> struct In;
  struct S { template <int U> friend struct In; };
};
template <class T> struct TO {
  template <class U> struct In;
  struct S { template <int U> friend struct In; };
};
template <class T> struct TDep {
  template <T U> struct In;
  struct S { template <int U> friend struct In; };
};

// Out-of-line member class template (elements_view::__iterator pattern):
// matching head accepted, mismatched head rejected at instantiation.
template <class V> struct View {
  template <bool B> class sentinel;
  template <bool B> class iter_ok;
  template <bool B> class iter_bad;
};
template <class V> template <bool B> class View<V>::iter_ok {
  template <bool C> friend class sentinel;
  int x = 1;
};
template <class V> template <bool B> class View<V>::iter_bad {
  template <int C> friend class sentinel;
};
template <class V> template <bool B> class View<V>::sentinel {
public:
  template <bool C> static int read(const iter_ok<C>& it) { return it.x; }
};

// Self-befriending via injected-class-name.
struct OInj {
  template <class U> struct In {
    template <int V> friend struct In;
  };
};

TO<int>::S s1;
TDep<int>::S d_ok;
TDep<long>::S d_bad;
View<int>::iter_bad<true> vbad;
View<int>::iter_ok<true> vok;
int view_use() { return View<int>::sentinel<false>::read(vok); }
OInj::In<int> inj;
