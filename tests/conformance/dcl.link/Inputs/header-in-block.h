// Included inside `extern "C" { }` by out-of-line-lookup-header-in-block-run.cpp.
int c_open(int);
inline int scale(int) { return 1; }
#ifdef __cplusplus
struct Handle {
  Handle();
  int size();
  int width;
  static int limit;
};
namespace legacy {
struct Handle { int size(); };
int open();
extern int limit;
}
#endif
