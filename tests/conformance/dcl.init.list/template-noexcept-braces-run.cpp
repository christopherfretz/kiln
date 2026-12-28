// [except.spec]: rebuilding the parameter reference in the exception
// specification must not discard the candidate over a repeated warning
// about the braces (WP-6441).
//@ expect: run
//@ std: c++11
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 1
extern "C" int printf(const char *, ...);
int hits;
void sink(const int &) noexcept {}
template <class T> void put(T t, int i) noexcept(noexcept(sink(int{{i}}))) { sink(int{{i}}); ++hits; }
int main() { put(1.5, 3); printf("%d %d\n", hits, (int)noexcept(put(1.5, 3))); }
