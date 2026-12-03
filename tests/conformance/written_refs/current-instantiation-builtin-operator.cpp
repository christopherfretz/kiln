// [temp.dep.type], [temp.inst]: a leading return type can select a builtin
// operator while rebuilding in the current instantiation. An operator
// with an operand that stays dependent resolves in the specialization.
//@ std: c++20
//@ written-refs: current-instantiation-builtin-operator.refs
//@ args: -fkiln-written-ref-keys

template<int N> struct I {};
struct Input { static constexpr int value = 3; };
template<class T> struct C {
  static constexpr int K = 2;
  static I<K * 2> ready();
  static I<K * T::value> dependent();
};
template<class T> I<C<T>::K * 2> C<T>::ready() { return {}; }
template<class T> I<C<T>::K * T::value> C<T>::dependent() { return {}; }
auto a = C<Input>::ready();
auto b = C<Input>::dependent();
