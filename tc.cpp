extern "C" int puts(const char *); struct R { constexpr R() {} ~R() { puts("~R"); } }; struct G { R r; int k = 0; }; struct Q { G g; }; template <class T> Q &&a{}; int main() { return a<int>.g.k; }
