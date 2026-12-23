extern const int A13;
const int B13 = A13;
const int A13 = 5;
int main(){ return *&B13; }
