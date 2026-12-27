// A declaration directly in a linkage specification without braces counts as
// `extern`: g++ defines no specialization of a template first declared so.
int sink(int x) { return x; }
extern "C++" template <class T> int f;
template <class T> int f = sink(1);
extern "C++" template <class T> int l;
template <class T> int l = [] { static int s = sink(3); return ++s; }();
template <class T> extern int e;
template <class T> int e = sink(1);
// With braces it is a definition, as is one with an initializer.
extern "C++" { template <class T> int b = sink(1); }
extern "C++" template <class T> int i = sink(1);
extern "C++" template <class T> thread_local int t;
template <class T> thread_local int t = sink(1);
// An explicit specialization is defined where it is written.
template <class T> extern int x;
template <> int x<int> = sink(1);
template <> inline int x<long> = sink(1);
template <> inline int x<char> = [] { static int s = sink(3); return ++s; }();
extern "C++" template <class T> int y;
template <> inline int y<int> = sink(1);
template <> int y<char>;
const void* use(int n) {
  const void* a[] = {&f<int>, &l<int>, &e<int>, &b<int>, &i<int>, &t<int>,
                     &x<int>, &x<long>, &x<char>, &y<int>, &y<char>};
  return a[n];
}
