namespace app {
struct S { int x = 0; int y = 5; };
template <S V> int f() { return 1; }
}
int g() { return app::f<app::S{}>(); }
