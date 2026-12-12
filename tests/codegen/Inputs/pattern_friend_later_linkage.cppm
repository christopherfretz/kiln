export module pattern_friend_later;
export namespace n {
template <class T> struct C { friend void fresh(int); friend void plain(int); };
}
