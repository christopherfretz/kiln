// The first uses are inside a class that is not complete: in a class nested in it, where its own members come
// later; and before the end of the class, where the body of a friend is not read yet. In a member function's body and a
// default member initializer, here of a class in a lambda, the class is complete: no mark.
constexpr int in_friend(int);
template <class T> int nested = sizeof(T);
template <class T> int friend_ = in_friend(sizeof(T));
struct Outer {
  struct Inner { static constexpr int *use = &nested<Outer>; };
  int x[2];
};
struct Friend {
  friend constexpr int in_friend(int x) { return x; }
  static constexpr int *use = &friend_<int>;
};
enum E {
  one = [] {
    struct Local { static constexpr int size() { return sizeof(nested<Local>); } int *p = &nested<Local>; int x[2]; };
    return 1;
  }()
};
int main() { return *Outer::Inner::use + *Friend::use; }
