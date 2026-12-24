// The first uses see `Before`, and in a member function's body all classes of `S`, complete: no mark.
template <class T> int v = sizeof(T);
struct S {
  struct Before { char c[2]; };
  char size[sizeof(v<Before>)];
  int use() { return v<Before> + v<After>; }
  struct After {
    char c[3];
    ~After() {}
  };
};
int main() { return S().use(); }
