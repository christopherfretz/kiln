// An exception in a later turn of the loop that fills new T[n]{...}, while a
// temporary of the list is alive: every element built before is destroyed
// ([expr.new]/26, [except.ctor]/3).
#include <cstdio>
int made, gone, turn;
struct Tmp { ~Tmp() {} };
struct Y { Y() { if (++turn == 4) throw 1; ++made; } Y(const Y &) { ++made; } ~Y() { ++gone; } };
struct T { Y a; };
T mk(const Tmp & = Tmp()) { return T{}; }
void g(int n, bool s) { T *p = new T[n]{mk(), ({ if (s) return; T{}; })}; delete[] p; }
int main() { try { g(6, false); } catch (int) { std::puts("caught"); } std::printf("made %d destroyed %d\n", made, gone); }
