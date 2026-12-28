// A default argument and a default member initializer are built at their first use, here after `late` is defined;
// the variables they name are needed before, by the functions `before` calls, except the last two.
constexpr int late();
template <class T> int argument = late();
template <class T> int called = late();
template <class T> int member = late();
template <class T> int member_called = late();
template <class T> int nested = late();
template <class T> int argument_after = late();
template <class T> int member_after = late();

template <class T> int call() { return called<T>; }
template <class T> int member_call() { return member_called<T>; }
template <class T> struct A {
  static int f(int a = argument<T>) { return a; }
  static int g(int a = call<T>()) { return a; }
  static int h(int a = nested<T>) { return a; }
  static int i(int a = h()) { return a; }
  static int after(int a = argument_after<T>) { return a; }
};
template <class T> struct M { int n = member<T>; };
template <class T> struct N { int n = member_call<T>(); };
template <class T> struct After { int n = member_after<T>; };
template <class T> int uses() { return A<T>::f() + A<T>::g() + A<T>::i() + M<T>{}.n + N<T>{}.n; }

int before() { return uses<int>(); }
constexpr int late() { return 5; }
int after() { return A<int>::f() + A<int>::g() + A<int>::i() + M<int>{}.n + N<int>{}.n; }
int only_after() { return A<int>::after() + After<int>{}.n; }
int main() { return before() + after() + only_after(); }
