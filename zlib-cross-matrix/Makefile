# Linux x86-64 acceptance drivers. Each uses the pinned reference headers.
CC ?= cc
CFLAGS ?= -O2 -g -Wall -Wextra
ROOT := $(abspath ..)
REFERENCE := $(ROOT)/build/reference/current
TARGET := $(ROOT)/build/rust/x86_64-unknown-linux-gnu/release
BIN := $(ROOT)/build/matrix
CORPUS := canterbury-corpus/canterbury
MODE ?= both
JOBS ?= 12
DRIVER := $(BIN)/zlib-rust-$(MODE)
REF_DRIVER := $(BIN)/zlib-reference
FLAGS_inflate = -DMATRIX_INFLATE_ONLY
FLAGS_deflate = -DMATRIX_DEFLATE_ONLY
FLAGS_both =
TEST_ARGS := --jobs $(JOBS) --reference-driver $(REF_DRIVER) --mode $(MODE) --keep-failures $(BIN)/failures

.PHONY: all reference commit milestone full
all: reference
reference: $(REF_DRIVER)
ifneq ($(MODE),c-only)
all: $(DRIVER)
TEST_ARGS += --target-driver $(DRIVER)
endif

$(BIN):
	mkdir -p $@

$(REF_DRIVER): LIB := $(REFERENCE)/libz.so.1
$(REF_DRIVER): $(REFERENCE)/libz.so.1
$(DRIVER): LIB := $(TARGET)/libz.so.1
$(DRIVER): EXTRA := $(FLAGS_$(MODE))
$(DRIVER): $(TARGET)/libz.so.1
$(REF_DRIVER) $(DRIVER): zlib-api-driver.c verify-loaded.h $(REFERENCE)/zlib.h $(REFERENCE)/zconf.h | $(BIN)
	$(CC) $(CFLAGS) -fPIC -pie -I$(REFERENCE) $(EXTRA) -DEXPECT_ZLIB='"$(LIB)"' \
	    -o $@ zlib-api-driver.c $(LIB) -Wl,-rpath,$(dir $(LIB)) -ldl
	$@ --identity

commit: all
	python3 cross-zlib-matrix.py $(CORPUS) $(TEST_ARGS) --commit-subset --sample-configs 20 --seed 1

milestone: all
	python3 cross-zlib-matrix.py $(CORPUS) $(TEST_ARGS) --sample-configs 200 --seed 1

full: all
	test "$(MODE)" = both
	python3 cross-zlib-matrix.py $(CORPUS) $(TEST_ARGS)
