//@ expect: run
//@ std: c++20
// WP-5656: [temp.inst]/3, [basic.def.odr]/10: the default member initializer
// of a class template specialization is instantiated once, here for a default
// argument no call uses. The constructor it names is then used by the
// instantiation, not by the argument: `main` initializes with the same
// initializer and needs `R<int>::R()` defined (it was an undefined reference).
int count;
template<class T> struct R { R() { ++count; } };
template<class T> struct H { R<T> r{}; int n = 0; };
void uncalled(H<int> h = {}) { (void)h; }
void called(H<long> h = {}) { (void)h; }
int main() {
  H<int> h = {};
  called();
  called({});
  return h.n + count - 3;
}
