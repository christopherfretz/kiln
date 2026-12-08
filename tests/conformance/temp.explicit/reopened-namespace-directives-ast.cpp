// [temp.explicit]/2, [namespace.def] (spec/ast.md §4.1, §4.3, WP-4738):
// Non-class explicit instantiation directives (member function, variable, static
// data member, member class) across reopened namespaces stay hidden from
// `-fdump-ast` to match the clang oracle while remaining in `members(opening)`
// for namespace views, and variable/static-member explicit instantiation
// definitions do not carry `extern`.
//@ expect: ast
//@ oracle: clang
//@ std: c++20
namespace n {
  template<class T> struct B {
    struct In {};
    int get() { return 1; }
    static long s;
  };
  template<class T> long B<T>::s = 7;
  template<class T> T v = 1;

  template<> struct B<char>::In {};

  extern template int B<long>::get();
  extern template int v<int>;
  extern template long B<long>::s;
  extern template struct B<short>::In;
}
namespace n {
  extern template struct B<char>::In;
  template int B<long>::get();
  template int v<int>;
  template long B<long>::s;
  template struct B<short>::In;
}
long use() { return n::v<int> + n::B<long>::s; }
