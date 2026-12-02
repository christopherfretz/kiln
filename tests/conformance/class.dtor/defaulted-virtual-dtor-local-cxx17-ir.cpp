// [class.dtor] (C++17): before C++20 destructors cannot be constexpr, so a
// local object with a defaulted virtual destructor still emits a destructor
// call. WP-3940.
//@ expect: ir
//@ std: c++17

struct S {
  virtual ~S() = default;
};
void local_defaulted() { S s; }
