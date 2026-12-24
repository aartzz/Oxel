use super::*;

/// One line for each symbol: how deep, kind, name, and its line counted from 1.
fn outline(language: &str, text: &str) -> Vec<String> {
    let line = |s: &Symbol| format!("{}{:?} {} {}", "  ".repeat(s.depth), s.kind, s.name, s.line + 1);
    symbols(language, text).iter().map(line).collect()
}

#[test]
fn rust() {
    let text = "/// Doc\npub struct A<T> {\n    x: T,\n}\n\nimpl<T> A<T> {\n    pub fn new() -> Self {\n        fn inner() {}\n    }\n}\n\nmod m {\n    const C: u8 = 1;\n}\nmacro_rules! say { () => {} }\n";
    assert_eq!(
        outline("rust", text),
        [
            "Struct A 2",
            "Class A<T> 6",
            "  Method new 7",
            "    Function inner 8",
            "Module m 12",
            "  Constant C 13",
            "Macro say 15",
        ]
    );
    let all = symbols("rust", text);
    assert_eq!(symbols_around(&all, 7).iter().map(|i| &*all[*i].name).collect::<Vec<_>>(), ["A<T>", "new", "inner"]);
    assert!(symbols_around(&all, 4).is_empty());
}

#[test]
fn unknown_languages_have_no_symbols() {
    assert!(symbols("json", "{\"a\": 1}").is_empty());
    assert!(!has_symbols("json"));
}

#[test]
fn every_query_compiles() {
    for &lang in queries::LANGUAGES {
        assert!(query(lang).is_some(), "query failed to compile for {lang}");
    }
}

#[test]
fn typescript() {
    let text = r#"export const VERSION = "1.0";

export interface Greeter {
    greet(name: string): string;
}

export type Mode = "fast" | "safe";

export enum Color {
    Red,
    Blue,
}

export class Engine implements Greeter {
    greet(name: string): string {
        const local = name.trim();
        return local;
    }
}

export const run = (n: number) => {
    const x = n + 1;
    return x;
};

function helper() {}
"#;
    assert_eq!(
        outline("typescript", text),
        [
            "Constant VERSION 1",
            "Interface Greeter 3",
            "  Method greet 4",
            "Type Mode 7",
            "Enum Color 9",
            "Class Engine 14",
            "  Method greet 15",
            "Function run 21",
            "Function helper 26",
        ]
    );
}

#[test]
fn tsx() {
    let text = r#"const TITLE = "Hi";

interface Props {
    label: string;
}

class Card {
    render() {
        const text = TITLE;
        return <div>{text}</div>;
    }
}

export const Button = ({ label }: Props) => {
    const clean = label.trim();
    return <button>{clean}</button>;
};
"#;
    assert_eq!(
        outline("tsx", text),
        ["Constant TITLE 1", "Interface Props 3", "Class Card 7", "  Method render 8", "Function Button 14",]
    );
}

#[test]
fn javascript() {
    let text = r#"const LIMIT = 10;

class Counter {
    constructor(start) {
        const init = start || 0;
        this.value = init;
    }

    inc() {
        this.value += 1;
    }
}

const double = (x) => {
    const res = x * 2;
    return res;
};

function reset() {
    const zero = 0;
    return zero;
}
"#;
    assert_eq!(
        outline("javascript", text),
        [
            "Constant LIMIT 1",
            "Class Counter 3",
            "  Method constructor 4",
            "  Method inc 9",
            "Function double 14",
            "Function reset 19",
        ]
    );
}

#[test]
fn python() {
    let text = r#"MAX_RETRIES = 3

class Client:
    TIMEOUT = 5

    @classmethod
    def from_env(cls):
        local = 1
        return cls()

    def fetch(self, url):
        data = url
        return data

def main():
    x = 1
    return x
"#;
    assert_eq!(
        outline("python", text),
        [
            "Constant MAX_RETRIES 1",
            "Class Client 3",
            "  Constant TIMEOUT 4",
            "  Method from_env 7",
            "  Method fetch 11",
            "Function main 15",
        ]
    );
}

#[test]
fn go() {
    let text = r#"package demo

const Version = "1.0"

type Runner interface {
	Run() error
}

type Server struct {
	Port int
}

type ID string

func (s *Server) Start() error {
	const local = 1
	return nil
}

func NewServer(port int) *Server {
	return &Server{Port: port}
}
"#;
    assert_eq!(
        outline("go", text),
        [
            "Constant Version 3",
            "Interface Runner 5",
            "Struct Server 9",
            "Type ID 13",
            "Method Start 15",
            "Function NewServer 20",
        ]
    );
}

#[test]
fn c() {
    let text = r#"#define MAX_LEN 64
#define ADD(a, b) ((a) + (b))

enum Mode {
    MODE_A,
    MODE_B,
};

struct Point {
    int x;
    int y;
};

typedef unsigned long ulong;

int sum(struct Point p) {
    int total = p.x + p.y;
    return total;
}

static char *name(void) {
    return "ok";
}
"#;
    assert_eq!(
        outline("c", text),
        [
            "Macro MAX_LEN 1",
            "Macro ADD 2",
            "Enum Mode 4",
            "Struct Point 9",
            "Type ulong 14",
            "Function sum 16",
            "Function name 21",
        ]
    );
}

#[test]
fn cpp() {
    let text = r#"#define LIMIT 10

namespace core {

enum class State { Idle, Busy };

class Worker {
public:
    void start() {
        int local = 0;
        (void)local;
    }
};

using Count = unsigned int;

void Worker::stop() {}

int main() {
    return 0;
}

}
"#;
    assert_eq!(
        outline("cpp", text),
        [
            "Macro LIMIT 1",
            "Module core 3",
            "  Enum State 5",
            "  Class Worker 7",
            "    Method start 9",
            "  Type Count 15",
            "  Method stop 17",
            "  Function main 19",
        ]
    );
}

#[test]
fn csharp() {
    let text = r#"namespace Demo {
    public interface IRunner {
        void Run();
    }

    public enum Status { Ready, Done }

    public struct Point {
        public int X { get; set; }
    }

    public class Worker : IRunner {
        public Worker() {}
        public void Run() {
            var local = 1;
        }
    }
}
"#;
    assert_eq!(
        outline("csharp", text),
        [
            "Module Demo 1",
            "  Interface IRunner 2",
            "    Method Run 3",
            "  Enum Status 6",
            "  Struct Point 8",
            "    Field X 9",
            "  Class Worker 12",
            "    Method Worker 13",
            "    Method Run 14",
        ]
    );
}

#[test]
fn java() {
    let text = r#"interface Greeter {
    String greet(String name);
}

enum Level {
    LOW,
    HIGH
}

class Service implements Greeter {
    Service() {}

    public String greet(String name) {
        String out = "hi " + name;
        return out;
    }
}
"#;
    assert_eq!(
        outline("java", text),
        [
            "Interface Greeter 1",
            "  Method greet 2",
            "Enum Level 5",
            "Class Service 10",
            "  Method Service 11",
            "  Method greet 13",
        ]
    );
}

#[test]
fn kotlin() {
    let text = r#"const val MAX = 10

typealias Name = String

interface Greeter {
    fun greet(name: Name): String
}

class Service : Greeter {
    val tag = "svc"

    override fun greet(name: Name): String {
        val local = name.trim()
        return local
    }
}

fun main() {
    val x = 1
}
"#;
    assert_eq!(
        outline("kotlin", text),
        [
            "Constant MAX 1",
            "Type Name 3",
            "Interface Greeter 5",
            "  Method greet 6",
            "Class Service 9",
            "  Constant tag 10",
            "  Method greet 12",
            "Function main 18",
        ]
    );
}

#[test]
fn swift() {
    let text = r#"let defaultPort = 8080

protocol Runnable {
    func run()
}

struct Config {
    init() {}
    func load() {
        let local = 1
        _ = local
    }
}

enum State {
    case idle
}

func start() {
    let x = 0
    _ = x
}
"#;
    assert_eq!(
        outline("swift", text),
        [
            "Constant defaultPort 1",
            "Interface Runnable 3",
            "  Method run 4",
            "Struct Config 7",
            "  Method init 8",
            "  Method load 9",
            "Enum State 15",
            "Function start 19",
        ]
    );
}

#[test]
fn ruby() {
    let text = r#"VERSION = "1.0"

module Rocket
  MAX_G = 4

  class Engine
    def initialize(name)
      local = name
      @name = local
    end

    def self.boot
      new("main")
    end
  end
end
"#;
    assert_eq!(
        outline("ruby", text),
        [
            "Constant VERSION 1",
            "Module Rocket 3",
            "  Constant MAX_G 4",
            "  Class Engine 6",
            "    Method initialize 7",
            "    Method boot 12",
        ]
    );
}

#[test]
fn php() {
    let text = r#"<?php
namespace Acme;

const LIMIT = 5;

interface Runner {
    public function run(): void;
}

class Worker implements Runner {
    public const TAG = "w";

    public function run(): void {
        $local = 1;
    }
}

function boot(): void {}
"#;
    assert_eq!(
        outline("php", text),
        [
            "Module Acme 2",
            "Constant LIMIT 4",
            "Interface Runner 6",
            "  Method run 7",
            "Class Worker 10",
            "  Constant TAG 11",
            "  Method run 13",
            "Function boot 18",
        ]
    );
}

#[test]
fn scala() {
    let text = r#"package demo

trait Runner {
  def run(): Unit
}

class Worker extends Runner {
  def run(): Unit = {
    val local = 1
    println(local)
  }
}

object Main {
  type Id = String
  def start(): Unit = {}
}
"#;
    assert_eq!(
        outline("scala", text),
        [
            "Module demo 1",
            "Interface Runner 3",
            "  Method run 4",
            "Class Worker 7",
            "  Method run 8",
            "Class Main 14",
            "  Type Id 15",
            "  Method start 16",
        ]
    );
}

#[test]
fn elixir() {
    let text = r#"defmodule Rocket do
  defmacro check(expr) do
    quote do: unquote(expr)
  end

  def launch(name) when is_binary(name) do
    step(name)
  end

  defp step(name) do
    name
  end
end
"#;
    assert_eq!(
        outline("elixir", text),
        ["Module Rocket 1", "  Macro check 2", "  Function launch 6", "  Function step 10",]
    );
}

#[test]
fn lua() {
    let text = r#"local M = {}

function M:start(port)
  local p = port or 80
  return p
end

function M.stop()
  return true
end

local helper = function(x)
  return x + 1
end

function main()
  return helper(1)
end
"#;
    assert_eq!(outline("lua", text), ["Method start 3", "Function stop 8", "Function helper 12", "Function main 16",]);
}

#[test]
fn zig() {
    let text = r#"const MAX = 10;

const Mode = enum {
    fast,
    safe,
};

const Counter = struct {
    n: usize,

    pub fn inc(self: *Counter) void {
        const step: usize = 1;
        self.n += step;
    }
};

pub fn main() void {
    const x: usize = 0;
    _ = x;
}
"#;
    assert_eq!(
        outline("zig", text),
        ["Constant MAX 1", "Enum Mode 3", "Struct Counter 8", "  Method inc 11", "Function main 17",]
    );
}

#[test]
fn bash() {
    let text = r#"#!/usr/bin/env bash
VERSION="1.0"

build() {
    local target="all"
    echo "$target"
}

function deploy {
    build
    echo "done"
}
"#;
    assert_eq!(outline("bash", text), ["Constant VERSION 2", "Function build 4", "Function deploy 9",]);
}

#[test]
fn sql() {
    let text = r#"CREATE TABLE users (
    id INT PRIMARY KEY,
    name TEXT NOT NULL
);

CREATE VIEW active_users AS
SELECT id, name
FROM users;

CREATE FUNCTION user_count()
RETURNS INT AS $$
    SELECT count(*) FROM users;
$$ LANGUAGE sql;
"#;
    assert_eq!(outline("sql", text), ["Struct users 1", "Type active_users 6", "Function user_count 10",]);
}

#[test]
fn css() {
    let text = r#"body {
    margin: 0;
}

.card, .panel {
    padding: 12px;
}

@media (min-width: 600px) {
    .card {
        padding: 24px;
    }
}

@keyframes fade {
    from { opacity: 0; }
    to { opacity: 1; }
}
"#;
    assert_eq!(outline("css", text), ["Class body 1", "Class .card, .panel 5", "Class .card 10", "Function fade 15",]);
}

#[test]
fn make() {
    let text = r#"CC := cc

all: build test

build:
	$(CC) -o app main.c

test: build
	./app --test

clean:
	rm -f app
"#;
    assert_eq!(outline("make", text), ["Function all 3", "Function build 5", "Function test 8", "Function clean 11",]);
}

#[test]
fn proto() {
    let text = r#"syntax = "proto3";

enum Status {
  STATUS_UNSPECIFIED = 0;
  STATUS_OK = 1;
}

message Request {
  message Meta {
    string id = 1;
  }
  Meta meta = 1;
}

service Rocket {
  rpc Launch(Request) returns (Request);
}
"#;
    assert_eq!(
        outline("proto", text),
        ["Enum Status 3", "Struct Request 8", "  Struct Meta 9", "Interface Rocket 15", "  Method Launch 16",]
    );
}

#[test]
fn graphql() {
    let text = r#"scalar DateTime

interface Node {
  id: ID!
}

enum Role {
  ADMIN
  USER
}

type User implements Node {
  id: ID!
  role: Role!
}

input CreateUser {
  name: String!
}

union SearchResult = User
"#;
    assert_eq!(
        outline("graphql", text),
        [
            "Type DateTime 1",
            "Interface Node 3",
            "Enum Role 7",
            "Struct User 12",
            "Struct CreateUser 17",
            "Type SearchResult 21",
        ]
    );
}

#[test]
fn markdown() {
    let text = r#"Guide
=====

Intro text.

## Setup

Steps here.

### Mac

Details.

## Usage

Run it.
"#;
    assert_eq!(
        outline("markdown", text),
        ["Heading Guide 1", "  Heading Setup 6", "    Heading Mac 10", "  Heading Usage 14",]
    );
    let all = symbols("markdown", text);
    assert_eq!(symbols_around(&all, 11).iter().map(|i| &*all[*i].name).collect::<Vec<_>>(), ["Guide", "Setup", "Mac"]);
}
