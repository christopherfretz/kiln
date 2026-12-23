extern int a[];
long diff() { const long v = &a[2] - &a[0]; return v; }
template <class T> long tdiff() { const T v = &a[2] - &a[0]; return v; }
bool cmp() { const bool v = &a[2] > &a[0]; return v; }
long x = tdiff<long>();
int a[4];
