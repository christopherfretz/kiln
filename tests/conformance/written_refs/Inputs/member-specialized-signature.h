#pragma once

template<class A, class B, class C> struct Signature {};
struct Input { using Z = int; };
struct In2 { using Z = short; };

template<class T> struct Member {
  template<class U> static void params(Signature<typename U::Z, typename U::Z, typename U::Z>,
                                        typename U::Z);
  template<class U> static void two(Signature<U, typename U::Z, typename U::Z> x);
  template<class U> static auto trail() -> Signature<typename U::Z, typename U::Z, typename U::Z>;
  template<class U> operator Signature<U, typename U::Z, typename U::Z>() const;
  template<class U> static void exception()
    noexcept(sizeof(Signature<typename U::Z, typename U::Z, typename U::Z>) > 0);
  template<class U> static void constrained()
    requires (sizeof(Signature<typename U::Z, typename U::Z, typename U::Z>) > 0);
  template<class U> static constexpr int with_default(
    int n = sizeof(Signature<typename U::Z, typename U::Z, typename U::Z>));
};

template<> template<class U>
void Member<Input>::params(Signature<typename U::Z, typename U::Z, typename U::Z>,
                           typename U::Z) {}
template<> template<class U>
void Member<Input>::two(Signature<U, typename U::Z, typename U::Z> x) {}
template<> template<class U>
auto Member<Input>::trail() -> Signature<typename U::Z, typename U::Z, typename U::Z> { return {}; }
template<> template<class U>
Member<Input>::operator Signature<U, typename U::Z, typename U::Z>() const { return {}; }
template<> template<class U>
void Member<Input>::exception()
  noexcept(sizeof(Signature<typename U::Z, typename U::Z, typename U::Z>) > 0) {}
template<> template<class U>
void Member<Input>::constrained()
  requires (sizeof(Signature<typename U::Z, typename U::Z, typename U::Z>) > 0) {}
template<> template<class U>
constexpr int Member<Input>::with_default(int n) { return n; }

template<class T> struct Generic {
  template<class U> static auto control(Signature<U, typename U::Z, typename U::Z>)
    -> Signature<typename U::Z, typename U::Z, typename U::Z>;
};
template<class T> template<class U>
auto Generic<T>::control(Signature<U, typename U::Z, typename U::Z>)
  -> Signature<typename U::Z, typename U::Z, typename U::Z> { return {}; }

template<class... Ts> struct Packed {
  template<class U> static void params(Ts..., Signature<U, typename U::Z, typename U::Z>);
};
template<> template<class U>
void Packed<int, long>::params(int, long, Signature<U, typename U::Z, typename U::Z>) {}
