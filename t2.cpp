extern "C" int puts(const char *); struct R { R() { puts("R"); } ~R() { puts("~R"); } }; struct G { R r; int k = 0; }; template <class T> const G &a{}; int main() { return a<int>.k; }
