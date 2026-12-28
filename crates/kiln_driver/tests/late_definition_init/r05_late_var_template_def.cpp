template<class T> extern const int vt;
int v = vt<int>;
template<class T> const int vt = 9;
int main() { return v; }
