// [expr.new]/2, [dcl.spec.auto], [dcl.type.auto.deduct]: `new auto`,
// `new auto*`, and `new decltype(auto)` reject ambiguous overload sets,
// undefined placeholder-return templates, non-object function/reference
// allocations, and uncalled non-static member function templates.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 33:9 error "new expression for type 'auto' has incompatible constructor argument of type '<overloaded function type>'"
//@ diag: 34:9 error "new expression for type 'auto *' has incompatible constructor argument of type '<overloaded function type>'"
//@ diag: 35:28 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 25:6 note "possible target for call"
//@ diag: 24:6 note "possible target for call"
//@ diag: 36:9 error "new expression for type 'auto' has incompatible constructor argument of type '<overloaded function type>'"
//@ diag: 37:9 error "new expression for type 'auto *' has incompatible constructor argument of type '<overloaded function type>'"
//@ diag: 38:28 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 22:24 note "possible target for call"
//@ diag: 39:13 error "cannot allocate function type 'int (int)' with new"
//@ diag: 40:13 error "cannot allocate reference type 'int (&)(long)' with new"
//@ diag: 41:21 error "call to non-static member function without an object argument"
//@ diag: 42:22 error "call to non-static member function without an object argument"
//@ diag: 44:20 error "reference to non-static member function must be called"
//@ diag: 29:36 note "possible target for call"
template<class T> auto undef_h(T);
template<class T> constexpr auto h(T) { return 1; }
void ovl(int);
void ovl(double);

struct S {
  template<class T> static constexpr auto sf(T) { return 1; }
  template<class T> constexpr auto mf(T) const { return 1; }
};

void test_neg() {
  (void)new auto(&ovl);
  (void)new auto*(&ovl);
  (void)new decltype(auto)(&ovl);
  (void)new auto(&undef_h<int>);
  (void)new auto*(&undef_h<int>);
  (void)new decltype(auto)(&undef_h<int>);
  (void)new decltype(auto)(h<int>);
  (void)new decltype(auto)((h<long>));
  (void)new auto(S::mf<int>);
  (void)new auto*(S::mf<double>);
  S s;
  (void)new auto(s.mf<short>);
}
