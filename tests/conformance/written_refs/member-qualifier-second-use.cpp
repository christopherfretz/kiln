// A member access whose qualifier is a typedef-name of a dependent class of
// the current instantiation (`x.X::get()`), after another use of the same
// name: the selection of `H<T, int>` that the access's qualifier makes has a
// place at that qualifier. Before, the place named the nearest other use, or
// the dump was an error ("a selection recorded under another component's
// position"). One class per form (WP-6280, spec/ast.md 18.14.12).
// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-qualifier-second-use.refs

template <class T, class U> struct H;
template <class T> struct H<T, int> {
  int v;
  static int sv;
  enum E { e };
  void get();
  template <class V> void f();
  ~H();
  H &operator=(const H &);
};

template <class T> struct Dot : H<T, int> {
  using X = H<T, int>;
  void s(Dot &x) { X::get(); x.X::get(); }
};
template struct Dot<char>;
template <class T> struct Arrow : H<T, int> {
  using X = H<T, int>;
  void s(Arrow *p) { X::get(); p->X::get(); }
};
template struct Arrow<char>;
template <class T> struct Field : H<T, int> {
  using X = H<T, int>;
  void s(Field &x) { X::get(); x.X::v = 1; }
};
template struct Field<char>;
template <class T> struct Static : H<T, int> {
  using X = H<T, int>;
  void s(Static &x) { X::get(); x.X::sv = 1; }
};
template struct Static<char>;
template <class T> struct Template : H<T, int> {
  using X = H<T, int>;
  void s(Template &x) { X::get(); x.X::template f<int>(); }
};
template struct Template<char>;
template <class T> struct Assign : H<T, int> {
  using X = H<T, int>;
  void s(Assign &x) { X::get(); x.X::operator=(x); }
};
template struct Assign<char>;
template <class T> struct Enumerator : H<T, int> {
  using X = H<T, int>;
  void s(Enumerator &x) { X::get(); (void)x.X::e; }
};
template struct Enumerator<char>;
template <class T> struct Address : H<T, int> {
  using X = H<T, int>;
  void s(Address &x) { X::get(); (void)&x.X::v; }
};
template struct Address<char>;
template <class T> struct Deref : H<T, int> {
  using X = H<T, int>;
  void s(Deref *p) { X::get(); (*p).X::get(); }
};
template struct Deref<char>;
template <class T> struct Local : H<T, int> {
  using X = H<T, int>;
  void s() { X::get(); Local y; y.X::get(); }
};
template struct Local<char>;

// The base is named through an alias template, and `X` through the
// injected-class-name of the base.
template <class T> using Alias = H<T, int>;
template <class T> struct AliasBase : Alias<T> {
  using X = Alias<T>;
  void s(AliasBase &x) { X::get(); x.X::get(); }
};
template struct AliasBase<char>;
template <class T> struct Injected : H<T, int> {
  using X = typename H<T, int>::H;
  void s(Injected &x) { X::get(); x.X::get(); }
};
template struct Injected<char>;

// The other use stands after the access, in two places, or in another member
// function.
template <class T> struct After : H<T, int> {
  using X = H<T, int>;
  void s(After &x) { x.X::get(); X::get(); }
};
template struct After<char>;
template <class T> struct Three : H<T, int> {
  using X = H<T, int>;
  void s(Three &x) { X::get(); x.X::get(); X::get(); }
};
template struct Three<char>;
template <class T> struct TwoFunctions : H<T, int> {
  using X = H<T, int>;
  void r() { X::get(); }
  void s(TwoFunctions &x) { x.X::get(); }
};
template struct TwoFunctions<char>;

// These were right before: a destructor name, two accesses and no other use,
// the class written out, an alias template, a second component, and a
// dependent object (no place at `X`: nothing is linked there).
template <class T> struct Destroy : H<T, int> {
  using X = H<T, int>;
  void s(Destroy &x) { X::get(); x.X::~X(); }
};
template struct Destroy<char>;
template <class T> struct TwoAccesses : H<T, int> {
  using X = H<T, int>;
  void s(TwoAccesses &x) { x.X::get(); x.X::get(); }
};
template struct TwoAccesses<char>;
template <class T> struct Spelled : H<T, int> {
  void s(Spelled &x) { H<T, int>::get(); x.H<T, int>::get(); }
};
template struct Spelled<char>;
template <class T> struct TemplateAlias : H<T, int> {
  template <class V> using X = H<T, V>;
  void s(TemplateAlias &x) { X<int>::get(); x.template X<int>::get(); }
};
template struct TemplateAlias<char>;
template <class T> struct Nested : H<T, int> {
  struct N { using X = H<T, int>; };
  void s(Nested &x) { N::X::get(); x.N::X::get(); }
};
template struct Nested<char>;
template <class T> struct Dependent {
  void s(T *y) { y->X::get(); y->X::get(); }
};
template struct Dependent<Dot<char>>;
