.PHONY: build run run-release deploy deploy-testing test

build:
	cargo build -r

run:
	cargo run

run-release:
	cargo run -r

deploy:
	sh scripts/deploy.sh 1.15 "$${SERVICE:-}"

deploy-testing:
	sh scripts/deploy.sh 1.15-testing "$${TEST_SERVICE:-}"

test:
	cargo test
