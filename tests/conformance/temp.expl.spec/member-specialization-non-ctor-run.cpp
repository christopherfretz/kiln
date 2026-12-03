// [temp.expl.spec]/2 (WP-4063): special-member matching also handles
// out-of-line destructor and conversion function specializations.
//@ expect: run
//@ args: -std=c++20

int destroyed;
template<class T> struct M {
  int value;
  ~M();
  explicit operator int() const;
};

// Clang accepts this specialization after the earlier implicit destructor call.
void destroy_before_definition() { M<int> x{7}; }
void destroy_explicitly(M<int>& x) { x.~M(); }
template<> M<int>::~M() { destroyed = value; }
template<> M<int>::operator int() const { return value + 1; }

int main() {
  destroy_before_definition();
  if (destroyed != 7)
    return 3;
  {
    M<int> x{4};
    if (static_cast<int>(x) != 5)
      return 1;
  }
  if (destroyed != 4)
    return 2;
}
