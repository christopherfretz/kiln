export module redeclared_exported;
export extern "C++" namespace n {
int f(int, int);
int f(long);
} // namespace n
export namespace q {
using n::f;
}
extern "C++" namespace n {
int f(int, int = 5);
int f(int, int b) { return b; }
int f(long) { return 2; }
} // namespace n
