// [class.abstract]/3, [dcl.init.list]/5: the elements of a non-empty
// std::initializer_list are objects of their class, however each of them is
// initialized. There is one error, at the list, or at the variable that the
// list initializes. An empty list has no elements, and a list of pointers has
// no objects of the class. kiln formed the array (WP-5869).
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 38:8 error "allocating an object of abstract class type 'const A'"
//@ diag: 28:51 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 39:8 error "allocating an object of abstract class type 'const A'"
//@ diag: 40:8 error "allocating an object of abstract class type 'const A'"
//@ diag: 41:28 error "allocating an object of abstract class type 'const A'"
//@ diag: 42:8 error "allocating an object of abstract class type 'const A'"
//@ diag: 43:11 error "allocating an object of abstract class type 'const A'"
//@ diag: 44:36 error "allocating an object of abstract class type 'const Lazy<int>'"
//@ diag: 31:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 49:54 error "allocating an object of abstract class type 'const A'"
//@ diag: 50:15 note "in instantiation of function template specialization 'dependent<A>' requested here"
namespace std {
using size_t = decltype(sizeof(0));
template <class E> class initializer_list {
  const E *b; size_t n;
public:
  initializer_list(); const E *begin() const; const E *end() const;
};
}
struct A { A(int = 0); A(const A &); virtual void f() = 0; };
template <class T> struct Lazy {
  Lazy(T);
  virtual void f() = 0;
};
A prvalue();
void list(std::initializer_list<A>);
void pointers(std::initializer_list<A *>);
struct FromList { FromList(std::initializer_list<A>); };
void u(A &a) {
  list({1, 2});
  list({a, a});
  list({prvalue()});
  std::initializer_list<A> variable = {1, 2};
  auto deduced = {a, a};
  FromList{1, 2};
  std::initializer_list<Lazy<int>> lazy = {1};
  list({});
  std::initializer_list<A> empty = {};
  pointers({&a, &a});
}
template <class T> void dependent(const T &t) { list({t}); }
template void dependent(const A &);
