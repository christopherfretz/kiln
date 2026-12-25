// [class.abstract]/3, [temp.inst]/2: a class template specialization that the
// declaration itself instantiates is checked once it is complete: a variable
// with an initializer (WP-1017 did it for one without) and an init-capture. A
// reference needs no object. kiln made the object (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 31:11 error "variable type 'Lazy<int>' is an abstract class"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 32:16 error "variable type 'Lazy<unsigned int>' is an abstract class"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 33:19 error "variable type 'Lazy<signed char>' is an abstract class"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 34:21 error "variable type 'Lazy<unsigned char>' is an abstract class"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 35:12 error "variable type 'Lazy<char>' is an abstract class"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 37:22 error "variable type 'Lazy<float>' is an abstract class"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 38:19 error "allocating an object of abstract class type 'Lazy<short>'"
//@ diag: 26:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
template <class T> struct Lazy {
  Lazy();
  Lazy(int);
  Lazy(const Lazy &);
  virtual void f() = 0;
};
Lazy<char> &c();
Lazy<short> &s();
Lazy<long> &l();
Lazy<int> copy = 1;
Lazy<unsigned> paren(1);
Lazy<signed char> list{1};
Lazy<unsigned char> array[1] = {1};
Lazy<char> from_lvalue = c();
void u() {
  static Lazy<float> local = 1;
  auto capture = [x = s()]() {};
  auto by_reference = [&x = l()]() {};
}
