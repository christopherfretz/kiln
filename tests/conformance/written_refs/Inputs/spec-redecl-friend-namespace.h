namespace legacy {
template <class T> constexpr auto peek(const T &t) -> decltype(t.secret) {
  return t.secret;
}
constexpr int peek(...) { return 0; }

class NoAccess {
  int secret = 0;
};
}
