// Member class and enum redeclarations describe single member entities
// ([class.mem.general], [temp.explicit]). The explicit instantiation of
// the enclosing template processes each member class once (WP-4034).
//@ expect: run
//@ std: c++20
//@ xfail(kiln): explicit instantiation treats member-class redeclarations as separate members

template<class T> struct InClass {
  class Inv;
  class Inv { public: static int value() { return sizeof(T); } };
};
template struct InClass<int>;

template<class T> struct OutOfLine { class Inv; };
template<class T> class OutOfLine<T>::Inv {
public:
  static int value() { return sizeof(T); }
};
template struct OutOfLine<char>;

template<class T> struct MemberEnum {
  enum class E : int;
  enum class E : int { value = sizeof(T) };
};
template struct MemberEnum<char>;
static_assert(int(MemberEnum<char>::E::value) == 1);

template<class T> struct Nested {
  struct Mid;
  struct Mid {
    struct Leaf;
    struct Leaf { static int value() { return sizeof(T); } };
  };
};
template struct Nested<short>;

template<class T> struct Extern {
  struct Inv;
  struct Inv { static int value() { return sizeof(T); } };
};
extern template struct Extern<int>;
template struct Extern<int>;

int main() {
  return InClass<int>::Inv::value() != sizeof(int)
      || OutOfLine<char>::Inv::value() != 1
      || Nested<short>::Mid::Leaf::value() != sizeof(short)
      || Extern<int>::Inv::value() != sizeof(int);
}
