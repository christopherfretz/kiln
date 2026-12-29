namespace std { class type_info; }
struct Base { virtual ~Base(); };
Base& one(); Base& two();
const std::type_info& use() { return typeid(one()); }
