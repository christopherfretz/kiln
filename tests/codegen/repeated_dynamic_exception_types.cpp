//@ args: -std=c++14
// Repeated dependent throw-lists share type substitutions in C++14.
struct A {};
struct B {};

template<class T>
void f2(void (*)() throw(T), void (*)() throw(T)) {}

template<class T>
void f4(void (A::*)() throw(T), void (A::*)() throw(T)) {}

template<class T>
void f5(void (A::*)() throw(T), void (B::*)() throw(T)) {}

struct S {
  template<class T>
  static void b(void (A::*)() throw(T), void (*)() throw(T)) {}
};

void use() {
  f2<int>(nullptr, nullptr);
  f4<int>(nullptr, nullptr);
  f5<int>(nullptr, nullptr);
  S::b<int>(nullptr, nullptr);
}
