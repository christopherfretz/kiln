inline int n = 7;
template <class U> int probe();
template <> int probe<int>();
template <class T> struct K { friend __attribute__((constructor)) int probe<int>(); };
int touch(...);
namespace acme { int touch(const K<int> &); }
