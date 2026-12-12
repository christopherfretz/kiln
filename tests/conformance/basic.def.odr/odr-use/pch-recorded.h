// The prefix of pch-recorded.cpp, built recording, and the header that
// include-recorded.cpp includes as text.
void prefix_fn();
inline void prefix_user() { prefix_fn(); }
template <class T> void prefix_call(T t) { t.run(); }
