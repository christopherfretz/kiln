// The forms next to a trivial default constructor. Each uses `f`, which is
// defined only after the variables, so it must be judged at the declaration:
// a value of 55 is set at start-up, not 30 or static data.
constexpr int f();
struct Init {
  int v = f();
};
struct User {
  int v;
  constexpr User() : v(f()) {}
};
struct Base : Init {
  int w;
};
struct Member {
  int w;
  User u[2];
};
struct Mutable {
  mutable int m = f();
};
int thirty = 30, fifty = 55;
struct Ref {
  int &r = f() == 55 ? fifty : thirty;
};
template <class T> struct C {
  T t;
};
Init init;
User user;
Base base;
Member member;
Mutable mut;
Ref ref;
C<Init> spec;
Init array[2];
inline User inl;
thread_local Init tls;
struct S {
  static User member;
};
User S::member;
C<User> &local() {
  static C<User> l;
  return l;
}
constexpr int f() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() {
  bool ok = init.v == 55 && user.v == 55 && base.v == 55 &&
            member.u[1].v == 55 && mut.m == 55 && ref.r == 55 &&
            spec.t.v == 55 && array[1].v == 55 && inl.v == 55 && tls.v == 55 &&
            S::member.v == 55 && local().t.v == 55;
  return ok ? 5 : 6;
}
