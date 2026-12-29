#line 1 "unit.cpp"
void fail(const char* cond, const char* file, int line, const char* fn);
#define CHECK(c) ((c) ? (void)0 : fail(#c, __FILE__, __LINE__, __PRETTY_FUNCTION__))


namespace app {
inline int half(int v) { CHECK(v % 2 == 0); return v / 2; }
}
int use(int v) { return app::half(v); }
