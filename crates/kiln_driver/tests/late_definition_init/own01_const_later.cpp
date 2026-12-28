extern const int RecurseA;
const int RecurseB = RecurseA;
const int RecurseA = 10;
int main(){ return *&RecurseB; }
