#include "$B/wp-5619-probes/shapes/07-user-iterator.cpp"
template <class T> int h() { int r = 0; for (int v : qr) { r += v; } return r; }
int uh = h<int>();
int k() { int r = 0; template for (constexpr int v : qr) { r += v; } return r; }
