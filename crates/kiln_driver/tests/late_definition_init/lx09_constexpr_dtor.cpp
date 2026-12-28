struct Lit{int v; constexpr ~Lit(){} }; extern const int z; Lit l{z}; Lit l2{2}; const int z=9; int main(){return l.v+l2.v;}
