#line 1 "unit.cpp"
#define STR(x) #x
void log(const char*, const char*);
namespace application {
void bare(int) { log("m", __PRETTY_FUNCTION__); }
void extension(int) { log("m", __extension__ __PRETTY_FUNCTION__); }
void nested(int) { log("m", (__extension__ (__extension__ (__PRETTY_FUNCTION__)))); }
char index(int) { return (__extension__ __PRETTY_FUNCTION__)[0]; }
char cast(int) { return static_cast<decltype((__PRETTY_FUNCTION__))>(__PRETTY_FUNCTION__)[0]; }
char made(int) { return (__extension__ "name " STR(application))[0]; }
char written(int) { return (__extension__ "new")[0]; }
char dropped(int) { return (__PRETTY_FUNCTION__)[0]; }
char shorter(int) { return reinterpret_cast<const char(&)[5]>(__PRETTY_FUNCTION__)[0]; }
char length(int) { return sizeof(__extension__ __PRETTY_FUNCTION__); }
char aligned(int) {
  typedef __typeof__(__PRETTY_FUNCTION__) name __attribute__((aligned(32)));
  return const_cast<name&>(__PRETTY_FUNCTION__)[0];
}
}
