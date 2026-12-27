// [temp.inst]/4, [temp.friend]: a friend declaration in a class template
// names a member of a class template specialization (`Tank<int>::level(int)`)
// before the specialization's member is instantiated. The friend only
// redeclares the member: a use still instantiates its definition, whether the
// befriending class was instantiated before, by the member's body or never,
// and whether the member is defined outside its class or inside.
// docs/status/deviations.md has the row.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 emit no definition of the befriended member ("undefined reference to `Tank<int>::level(int)'")
template <class T> struct Tank { int level(int); };
template <class T> class Meter {
  friend int Tank<int>::level(int);
  static int reading;
};
template <class T> int Meter<T>::reading = 7;
template <class T> int Tank<T>::level(int n) { return Meter<int>::reading + n; }

// The befriending class is instantiated first.
template <class T> struct Valve { int flow(); };
template <class T> class Gauge {
  friend int Valve<int>::flow();
  static int turns() { return 5; }
};
Gauge<int> gauge;
template <class T> int Valve<T>::flow() { return Gauge<int>::turns(); }

// The befriending class is never instantiated.
template <class T> struct Pump { int rate(); };
template <class T> class Dial { friend int Pump<int>::rate(); };
template <class T> int Pump<T>::rate() { return 3; }

// The member is defined in its class.
template <class T> class Scale;
template <class T> struct Pipe {
  int width() { return Scale<T>::unit(); }
};
template <class T> class Scale {
  friend int Pipe<int>::width();
  static int unit() { return 2; }
};

int main() {
  Tank<int> tank;
  if (tank.level(1) != 8)
    return 1;
  if (Valve<int>().flow() != 5)
    return 2;
  if (Pump<int>().rate() != 3)
    return 3;
  if (Pipe<int>().width() != 2)
    return 4;
  return 0;
}
