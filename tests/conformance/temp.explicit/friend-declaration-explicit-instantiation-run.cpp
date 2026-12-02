// [temp.explicit]/10 and [class.friend]: an explicit class instantiation
// does not define the namespace functions it declares as friends.
//@ expect: run
//@ std: c++26
//@ exit: 0
template<class T> struct F { friend int df(T); };
template struct F<int>;
template struct F<long>;
int df(int x) { return x + 1; }
int df(long x) { return x + 2; }

template<class T> struct Implicit { friend int implicit_friend(T); };
Implicit<char> instance;
int implicit_friend(char x) { return x + 3; }

int main() {
  return df(4) != 5 || df(4L) != 6 || implicit_friend('a') != 'a' + 3;
}
