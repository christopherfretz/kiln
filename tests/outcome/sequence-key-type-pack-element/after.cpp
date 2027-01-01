template<class... Ts> __type_pack_element<0, Ts...> pick(Ts...) { return {}; }
int main() { return pick(1, 'a'); }
