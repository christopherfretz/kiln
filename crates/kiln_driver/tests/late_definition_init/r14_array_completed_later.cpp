extern int arr[];
int* v = &arr[3];
bool b = (&arr[3] == &arr[2]+1);
int arr[5];
int main() { return b && v == arr+3; }
