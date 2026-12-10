// [dcl.attr.deprecated]/4, [class.qual], [class.friend] (WP-4995):
// a deprecated class, enumeration, typedef, or type alias named as a
// nested-name-specifier component warns at its `::` (and a class template
// specialization at its template-name), including through dependent
// nested-name-specifiers upon instantiation. Injected-class-names,
// using-declaration shadows, out-of-line definitions of the deprecated
// class's own members, and deprecated contexts suppress the warning.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 172:26 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 190:6 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 191:6 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 192:6 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 193:13 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 194:15 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 195:18 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 196:15 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 197:20 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 197:6 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 198:21 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 198:6 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 199:6 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 199:8 warning "'DepM' is deprecated: inner"
//@ diag: 152:12 note "'DepM' has been explicitly marked deprecated here"
//@ diag: 200:15 warning "'DepM' is deprecated: inner"
//@ diag: 152:12 note "'DepM' has been explicitly marked deprecated here"
//@ diag: 200:13 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 201:10 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 205:13 warning "'IncOuter' is deprecated: inc"
//@ diag: 204:10 note "'IncOuter' has been explicitly marked deprecated here"
//@ diag: 208:19 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 209:16 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 211:32 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 212:33 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 213:25 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 214:46 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 215:17 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 224:15 warning "'DepE' is deprecated: en"
//@ diag: 222:8 note "'DepE' has been explicitly marked deprecated here"
//@ diag: 224:17 warning "'ea' is deprecated: en"
//@ diag: 222:8 note "'DepE' has been explicitly marked deprecated here"
//@ diag: 225:18 warning "'DepSE' is deprecated: sen"
//@ diag: 223:14 note "'DepSE' has been explicitly marked deprecated here"
//@ diag: 225:20 warning "'eb' is deprecated: sen"
//@ diag: 223:14 note "'DepSE' has been explicitly marked deprecated here"
//@ diag: 225:1 warning "'DepSE' is deprecated: sen"
//@ diag: 223:14 note "'DepSE' has been explicitly marked deprecated here"
//@ diag: 231:20 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 232:9 warning "'DepAlias' is deprecated: alias"
//@ diag: 229:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 233:6 warning "'DepTd' is deprecated: td"
//@ diag: 230:23 note "'DepTd' has been explicitly marked deprecated here"
//@ diag: 234:11 warning "'AliasToDep' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 235:19 warning "'DepAlias' is deprecated: alias"
//@ diag: 229:18 note "'DepAlias' has been explicitly marked deprecated here"
//@ diag: 236:21 warning "'AliasToDep' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 246:3 warning "'NS' is deprecated: ns"
//@ diag: 239:13 note "'NS' has been explicitly marked deprecated here"
//@ diag: 246:6 warning "'A' is deprecated: a"
//@ diag: 240:12 note "'A' has been explicitly marked deprecated here"
//@ diag: 246:9 warning "'B' is deprecated: b"
//@ diag: 241:14 note "'B' has been explicitly marked deprecated here"
//@ diag: 254:1 warning "'CT<double>' is deprecated: prim"
//@ diag: 250:28 note "'CT<double>' has been explicitly marked deprecated here"
//@ diag: 256:1 warning "'CT<long>' is deprecated: spec"
//@ diag: 252:21 note "'CT<long>' has been explicitly marked deprecated here"
//@ diag: 257:1 warning "'CT<int *>' is deprecated: prim"
//@ diag: 250:28 note "'CT<int *>' has been explicitly marked deprecated here"
//@ diag: 264:11 warning "'BoxIn' is deprecated: boxin"
//@ diag: 260:12 note "'BoxIn' has been explicitly marked deprecated here"
//@ diag: 265:16 warning "'BoxIn' is deprecated: boxin"
//@ diag: 260:12 note "'BoxIn' has been explicitly marked deprecated here"
//@ diag: 266:20 warning "'BoxIn' is deprecated: boxin"
//@ diag: 260:12 note "'BoxIn' has been explicitly marked deprecated here"
//@ diag: 278:37 warning "'HIn' is deprecated: hin"
//@ diag: 270:12 note "'HIn' has been explicitly marked deprecated here"
//@ diag: 295:8 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 304:22 warning "'LocalAlias' is deprecated: lal"
//@ diag: 303:22 note "'LocalAlias' has been explicitly marked deprecated here"
//@ diag: 309:18 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 311:16 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 314:12 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 317:18 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 323:12 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 324:8 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 351:23 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 352:8 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 354:9 warning "'m1' is deprecated"
//@ diag: 351:5 note "'m1' has been explicitly marked deprecated here"
//@ diag: 354:19 warning "'m2' is deprecated"
//@ diag: 352:17 note "'m2' has been explicitly marked deprecated here"
//@ diag: 354:29 warning "'m3' is deprecated"
//@ diag: 353:24 note "'m3' has been explicitly marked deprecated here"
//@ diag: 357:22 warning "'Outer' is deprecated: outer"
//@ diag: 149:10 note "'Outer' has been explicitly marked deprecated here"
//@ diag: 371:12 warning "'HB' is deprecated: hb"
//@ diag: 370:10 note "'HB' has been explicitly marked deprecated here"
//@ diag: 375:58 warning "'HB' is deprecated: hb"
//@ diag: 370:10 note "'HB' has been explicitly marked deprecated here"
//@ diag: 282:18 warning "'HIn' is deprecated: hin"
//@ diag: 291:22 note "in instantiation of function template specialization 'dep_fn<DepHost>' requested here"
//@ diag: 270:12 note "'HIn' has been explicitly marked deprecated here"
//@ diag: 283:18 warning "'HIn' is deprecated: hin"
//@ diag: 270:12 note "'HIn' has been explicitly marked deprecated here"
//@ diag: 284:24 warning "'HTM<int>' is deprecated: htm"
//@ diag: 274:30 note "'HTM<int>' has been explicitly marked deprecated here"
//@ diag: 285:17 warning "'HE' is deprecated: he"
//@ diag: 277:10 note "'HE' has been explicitly marked deprecated here"
//@ diag: 285:19 warning "'ha' is deprecated: he"
//@ diag: 277:10 note "'HE' has been explicitly marked deprecated here"
//@ diag: 286:18 warning "'HAl' is deprecated: hal"
//@ diag: 278:15 note "'HAl' has been explicitly marked deprecated here"
//@ diag: 288:5 warning "'HIn' is deprecated: hin"
//@ diag: 270:12 note "'HIn' has been explicitly marked deprecated here"
struct [[deprecated("outer")]] Outer {
  template<class T> struct In {};
  struct M { M() {} };
  struct [[deprecated("inner")]] DepM {};
  struct Inner {
    struct Leaf;
    static void g();
  };
  using A = int;
  static int x;
  static void f();
  enum E { e };
  enum class SE { se };
  Outer();
  ~Outer();
  operator int();
  struct OutM;
  template<class T> struct OutIn;
  template<class T> static void out_tf();
  M m_in_outer;
  Outer::M om_in_outer;
  void mem() { Outer::M local; (void)Outer::x; (void)local; }
  friend void fr1(Outer::M);
  friend void fr2(::Outer::M);
};

// Out-of-line definitions of Outer's own members: suppressed.
struct Outer::OutM { Outer::M* p; };
int Outer::x = 0;
void Outer::f() {}
template<class T> struct Outer::OutIn {};
template<class T> void Outer::out_tf() {}
Outer::Outer() {}
Outer::~Outer() {}
Outer::operator int() { return 0; }
struct Outer::Inner::Leaf {};
void Outer::Inner::g() {}
template<> struct Outer::In<int> {};
template struct Outer::In<double>;

// Direct uses of Outer as NNS.
Outer::M om;
Outer::In<char> oi;
Outer::A oa;
struct Outer::M* em;
int g1 = Outer::x;
void g2() { Outer::f(); }
int g3 = Outer::e;
Outer::E g4 = Outer::E::e;
Outer::SE g5 = Outer::SE::se;
Outer::DepM g6;
struct Outer::DepM* g7;
int Outer::* pm = nullptr;

// Incomplete deprecated class in pointer-to-member NNS.
struct [[deprecated("inc")]] IncOuter;
int IncOuter::* pm_inc = nullptr;

// Base specifier, mem-initializer, unevaluated contexts, decltype.
struct Sub : Outer::M {
  Sub() : Outer::M() {}
};
unsigned long sz = sizeof(Outer::M);
unsigned long al = alignof(Outer::M);
bool ne = noexcept(Outer::x);
constexpr bool rq = requires { typename Outer::M; };
struct Holder { Outer o; };
void use_decltype(Holder h) {
  decltype(h.o)::M dm;
  (void)dm;
}

// Enum and scoped enum NNS.
enum [[deprecated("en")]] DepE { ea };
enum class [[deprecated("sen")]] DepSE { eb };
int ev1 = DepE::ea;
DepSE ev2 = DepSE::eb;

// Typedef and alias NNS (deprecated alias, alias to deprecated class).
struct Plain { struct M {}; static int x; };
using DepAlias [[deprecated("alias")]] = Plain;
typedef Plain DepTd [[deprecated("td")]];
using AliasToDep = Outer;
DepAlias::M am1;
DepTd::M am2;
AliasToDep::M am3;
int av1 = DepAlias::x;
int av2 = AliasToDep::x;

// Multi-segment NNS (namespace + nested deprecated classes).
namespace [[deprecated("ns")]] NS {
  struct [[deprecated("a")]] A {
    struct [[deprecated("b")]] B {
      struct C {};
    };
  };
}
NS::A::B::C multi;

// Class template specialization NNS (primary, explicit spec, partial spec)
// and member class of class template specialization.
template<class T> struct [[deprecated("prim")]] CT { struct M {}; };
template<> struct CT<int> { struct M {}; };
template<> struct [[deprecated("spec")]] CT<long> { struct M {}; };
template<class T> struct [[deprecated("part")]] CT<T*> { struct M {}; };
CT<double>::M ct1;
CT<int>::M ct2;
CT<long>::M ct3;
CT<int*>::M ct4;

template<class T> struct Box {
  struct [[deprecated("boxin")]] BoxIn {
    struct Leaf {};
  };
};
Box<int>::BoxIn* bi1;
Box<int>::BoxIn::Leaf bi2;
int Box<int>::BoxIn::* bi3 = nullptr;

// Dependent NNS instantiated in templates (including multiline `::`).
struct DepHost {
  struct [[deprecated("hin")]] HIn {
    struct Leaf {};
    static int y;
  };
  template<class U> struct [[deprecated("htm")]] HTM {
    struct Leaf {};
  };
  enum [[deprecated("he")]] HE { ha };
  using HAl [[deprecated("hal")]] = HIn;
};
template<class T>
void dep_fn() {
  typename T::HIn::Leaf l1;
  int v1 = T::HIn::y;
  typename T::template HTM<int>::Leaf l2;
  int v2 = T::HE::ha;
  typename T::HAl::Leaf l3;
  typename T::HIn
    ::Leaf l4;
  (void)l1; (void)v1; (void)l2; (void)v2; (void)l3; (void)l4;
}
void call_dep_fn() { dep_fn<DepHost>(); }

// Non-dependent NNS inside a template warns once at parse time, not per inst.
template<class T> struct NonDepHolder {
  Outer::M m;
  T t;
};
NonDepHolder<int> ndh1;
NonDepHolder<double> ndh2;

// Deprecated dependent alias in a class template.
template<class T> struct DepAliasBox {
  using LocalAlias [[deprecated("lal")]] = T;
  typename LocalAlias::M m;
};
DepAliasBox<Plain> dab;

// Injected-class-name and using-shadow suppression.
struct Derived : Outer {
  using Outer::M;
  using ::Outer::f;
  void g() {
    Outer::M m1;
    ::Outer::M m2;
    Derived::Outer::M m3;
    this->Outer::f();
    this->::Outer::f();
    (void)m1; (void)m2; (void)m3;
  }
};
void test_injected(Derived d) {
  d.Outer::f();
  d.::Outer::f();
  Outer::Outer::M m4;
  (void)m4;
}
namespace Wrap {
  using ::Outer;
}
Wrap::Outer::M wrapped_m;
template<class T> void dep_injected() {
  typename T::Outer::M m;
  (void)m;
}
void call_dep_injected() { dep_injected<Derived>(); }

// Suppression contexts: deprecated function/struct/decl, alias template, friends.
[[deprecated]] void dep_ctx_fn() {
  Outer::M m;
  int v = Outer::x;
  (void)m; (void)v;
}
struct [[deprecated]] DepCtxStruct {
  Outer::M m;
};
[[deprecated]] Outer::M dep_var;
[[deprecated]] Outer::M dep_ret();
template<class T> using AliasTmplNns = Outer::M;
AliasTmplNns<int> atn;
void block_scope_delay() {
  [[deprecated]] Outer::M m1;
  Outer::M m2 [[deprecated]];
  static Outer::M m3 [[deprecated]];
  (void)m1; (void)m2; (void)m3;
}
struct NonDepFriendHost {
  friend struct Outer::M;
  friend void Outer::f();
  template<class T> friend struct Outer::In;
  template<class T> friend void Outer::out_tf();
};
struct [[deprecated]] DepFriendHost {
  friend struct Outer::M;
  friend void Outer::f();
};

// Dependent member-access qualifiers: unqualified first component on a
// dependent object stays silent at definition (and on injected-class-name
// instantiation), while a global-qualified `t.::HB::k` still warns.
struct [[deprecated("hb")]] HB { int k; static void f(); };
struct H : HB {};
template<class T> int dep_mem_dot(T t) { return t.HB::k; }
template<class T> int dep_mem_arrow(T* t) { return t->HB::k; }
template<class T> void dep_mem_call(T* p) { p->HB::f(); }
template<class T> int dep_mem_global(T t) { return t.::HB::k; }
int dep_mem_res = dep_mem_dot(H{});
