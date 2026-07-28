#include <stdio.h>
#include <stdlib.h>

void io_print_string(const char *s) {
    printf("%s", s);
}

void io_print_int(long long i) {
    printf("%lld", i);
}

void io_print_float(double f) {
    printf("%f", f);
}

void io_print_bool(int b) {
    printf("%s", b ? "true" : "false");
}

void io_print_ln(void) {
    printf("\n");
}

char* io_read_line(void) {
    char *buf = NULL;
    size_t len = 0;
    if (getline(&buf, &len, stdin) == -1) {
        free(buf);
        return NULL;
    }
    return buf;
}
