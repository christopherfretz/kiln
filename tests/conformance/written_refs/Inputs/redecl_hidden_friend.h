#pragma once
namespace legacy {
class Later;
class Engine {
  int v = 0;
  friend void helper(Engine &);
  friend void helper(Engine &, int);
  friend void either(Engine &, Later &);
  friend bool operator==(const Engine &, const Engine &);
  friend int operator""_ticks(unsigned long long);
  template <class T> friend void each(Engine &, T);
  friend void mixed(Engine &);
  friend void used(Engine &);
  friend void part(Engine &);

public:
  int get() const { return v; }
};
void mixed(int);
void part(int);
class Later {
  int w = 0;
  friend void either(Engine &, Later &);
};
inline namespace v1 {
class Inner {
  int v = 0;
  friend void inner(Inner &);
  friend void nested(Inner &);
};
} // namespace v1
struct Plain {};
template <class T> class Instantiated {
  friend void once(Plain &);
  friend void joined(Plain &);
  friend void own(Instantiated &);
};
template class Instantiated<int>;
void joined(Plain &);
template <class T> class Uninstantiated {
  friend void pattern(Plain &);
};
void pattern(Plain &);
void before(Plain &);
class Visible {
  friend void before(Plain &);
  friend void after(Plain &);
};
void after(Plain &);
} // namespace legacy
