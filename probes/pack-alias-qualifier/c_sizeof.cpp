struct B { static int f() { return 1; } int m() { return 1; } static constexpr int s = 1; };
template <class U> using Alias = B; template <class U> struct W { using t = B; static int g() { return 1; } }; template <class U> using Used = typename W<U>::t;
template <class... Ts> int k(B *p) { (void)p; return (int(sizeof(Alias<Ts>) > 0) + ... + 3); }
int main() { B b; return k<int, long>(&b) == 5 ? 0 : 1; }
