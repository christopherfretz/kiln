// The decl-specifiers are parsed before the qualified declarator-id.
// Rebuilding them in the current instantiation resolves each written member
// name in the pattern, including names inside a decltype operand.
//@ written-refs: current-instantiation-leading-type.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template<class A, int N, class B> struct Mix {};
struct Input { static constexpr int value = 2; };
struct Base { using T0 = short; static constexpr int N = 1; };
template<class T> struct C : Base {
  using Base::T0;
  using Base::N;
  struct Nested { using T1 = long; };
  using R = unsigned;
  T0 plain();
  typename Nested::T1 nested();
  static T0 value;
  Mix<typename C<T>::R, sizeof(typename C<T>::R), typename C<T>::R> repeated(R);
  decltype(N + T::value) expression();
};
template<class T> typename C<T>::T0 C<T>::plain() { return 7; }
template<class T> typename C<T>::Nested::T1 C<T>::nested() { return 8; }
template<class T> typename C<T>::T0 C<T>::value = 9;
template<class T>
Mix<typename C<T>::R, sizeof(typename C<T>::R), typename C<T>::R>
C<T>::repeated(typename C<T>::R) { return {}; }
template<class T> decltype(C<T>::N + T::value) C<T>::expression() { return 10; }
int run() {
  C<Input> c;
  c.repeated(0);
  return c.plain() + c.nested() + c.value + c.expression();
}
