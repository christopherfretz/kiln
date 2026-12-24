// A member that is not virtual waits for the end of the unit.
int peek();
int early = peek();
template <class T> struct S {
  constexpr int f() const;
};
constexpr int k(const S<int> &s) { return s.f(); }
template <class T> constexpr int S<T>::f() const { return 5; }
int v = k(S<int>());
int peek() { return v; }
int main() { return early * 10 + peek(); }
