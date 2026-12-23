using info = decltype(^^int);
struct S { int a; static int s; int g(); static int sg(); enum { me }; struct M { }; template<class T> int mt();
  static consteval info a1() { return ^^a; }
  static consteval info a2() { return ^^s; }
  static consteval info a3() { return ^^g; }
  static consteval info a4() { return ^^sg; }
  static consteval info a5() { return ^^me; }
  static consteval info a6() { return ^^M; }
  static consteval info a7() { return ^^mt; }
  static consteval info a8() { return ^^S; }
  int c1() { return a; } int c2() { return s; } int c3() { return g(); } int c4() { return sg(); } int c5() { return me; } M c6(); int c7() { return mt<int>(); }
};
