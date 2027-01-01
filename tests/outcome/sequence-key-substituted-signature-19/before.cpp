namespace legacy {
template<class T, T...> struct Seq {};

template<class K> struct C {
    template<int N>
    __make_integer_seq<Seq, __type_pack_element<0, K>, N> h() { return {}; }
};
}

int main() { (void)legacy::C<int>{}.h<2>(); }
