// [expr.new]/2, [dcl.type.auto.deduct]: placeholder type deduction in
// new-expressions rejects parenthesized and nested braced initializer lists
// (both unconstrained and constrained, compound placeholders, decltype(auto),
// and dependent template patterns / pack expansions) without deducing 'void'
// or cascading into incomplete-type or constraint errors.
//@ std: c++20
//@ args: -ferror-limit=0
//@ expect: compile-fail
//@ strict-diags
//@ diag: 60:21 error "cannot deduce actual type for 'auto' from parenthesized initializer list"
//@ diag: 61:27 error "cannot deduce actual type for 'Small auto' from parenthesized initializer list"
//@ diag: 62:27 error "cannot deduce actual type for 'Small auto' from parenthesized initializer list"
//@ diag: 63:21 error "cannot deduce actual type for 'auto' from parenthesized initializer list"
//@ diag: 64:21 error "cannot deduce actual type for 'auto' from parenthesized initializer list"
//@ diag: 65:23 error "cannot deduce actual type for 'auto *' from parenthesized initializer list"
//@ diag: 66:31 error "cannot deduce actual type for 'decltype(auto)' from parenthesized initializer list"
//@ diag: 67:37 error "cannot deduce actual type for 'Small decltype(auto)' from parenthesized initializer list"
//@ diag: 68:21 error "cannot deduce actual type for 'auto' from nested initializer list"
//@ diag: 69:27 error "cannot deduce actual type for 'Small auto' from nested initializer list"
//@ diag: 70:27 error "cannot deduce actual type for 'Small auto' from nested initializer list"
//@ diag: 71:21 error "cannot deduce actual type for 'auto' from nested initializer list"
//@ diag: 72:21 error "cannot deduce actual type for 'auto' from nested initializer list"
//@ diag: 73:23 error "cannot deduce actual type for 'auto *' from nested initializer list"
//@ diag: 74:31 error "cannot deduce actual type for 'decltype(auto)' from nested initializer list"
//@ diag: 75:37 error "cannot deduce actual type for 'Small decltype(auto)' from nested initializer list"
//@ diag: 83:28 error "cannot deduce actual type for 'Small auto' from parenthesized initializer list"
//@ diag: 84:22 error "cannot deduce actual type for 'auto' from parenthesized initializer list"
//@ diag: 85:28 error "cannot deduce actual type for 'Small auto' from nested initializer list"
//@ diag: 86:22 error "cannot deduce actual type for 'auto' from nested initializer list"
//@ diag: 87:30 error "cannot deduce actual type for 'Same<T> auto' from parenthesized initializer list"
//@ diag: 88:30 error "cannot deduce actual type for 'Same<T> auto' from nested initializer list"
//@ diag: 89:27 error "cannot deduce actual type for 'auto T::*' from parenthesized initializer list"
//@ diag: 90:27 error "cannot deduce actual type for 'auto T::*' from nested initializer list"
//@ diag: 96:21 error "cannot deduce actual type for 'auto' from parenthesized initializer list"
//@ diag: 102:3 note "in instantiation of function template specialization 'test_pack<int>' requested here"
//@ diag: 97:21 error "cannot deduce actual type for 'auto' from nested initializer list"
//@ diag: 96:12 error "new expression for type 'auto' requires a constructor argument"
//@ diag: 103:3 note "in instantiation of function template specialization 'test_pack<>' requested here"
//@ diag: 97:12 error "new expression for type 'auto' requires a constructor argument"
//@ diag: 96:21 error "new expression for type 'auto' contains multiple constructor arguments"
//@ diag: 104:3 note "in instantiation of function template specialization 'test_pack<int, int>' requested here"
//@ diag: 97:21 error "new expression for type 'auto' contains multiple constructor arguments"

template <class T> concept Small = sizeof(T) <= 4;
template <class T, class U> concept Same = __is_same(T, U);

struct SmallAgg {
  int x;
};

void test_ok_aggregate_cast() {
  auto *ok1 = new auto(SmallAgg{1});
  auto *ok2 = new Small auto(SmallAgg{1});
  auto *ok3 = new auto{SmallAgg{1}};
  auto *ok4 = new Small auto{SmallAgg{1}};
  (void)ok1; (void)ok2; (void)ok3; (void)ok4;
}

void test_paren_and_nested_init_lists() {
  auto a = new auto({1});
  auto b = new Small auto({1.0});
  auto c = new Small auto({1});
  auto d = new auto({1, 2});
  auto e = new auto({});
  auto f = new auto *({1});
  auto g = new decltype(auto)({1});
  auto h = new Small decltype(auto)({1.0});
  auto i = new auto{{1}};
  auto j = new Small auto{{1.0}};
  auto k = new Small auto{{1}};
  auto l = new auto{{1, 2}};
  auto m = new auto{{}};
  auto n = new auto *{{1}};
  auto o = new decltype(auto){{1}};
  auto p = new Small decltype(auto){{1.0}};
  (void)a; (void)b; (void)c; (void)d;
  (void)e; (void)f; (void)g; (void)h;
  (void)i; (void)j; (void)k; (void)l;
  (void)m; (void)n; (void)o; (void)p;
}

template <class T> void test_dependent_def() {
  auto p1 = new Small auto({T{}});
  auto p2 = new auto({T{}});
  auto p3 = new Small auto{{T{}}};
  auto p4 = new auto{{T{}}};
  auto p5 = new Same<T> auto({1});
  auto p6 = new Same<T> auto{{1}};
  auto p7 = new auto T::*({1});
  auto p8 = new auto T::*{{1}};
  (void)p1; (void)p2; (void)p3; (void)p4;
  (void)p5; (void)p6; (void)p7; (void)p8;
}

template <class... Ts> void test_pack(Ts... xs) {
  auto a = new auto({xs}...);
  auto b = new auto{{xs}...};
  (void)a; (void)b;
}

void instantiate_packs() {
  test_pack(1);
  test_pack();
  test_pack(1, 2);
}
