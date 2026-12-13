// 設定画面の項目。左の一覧と、各ページの見出しで同じアイコンを使う
import about from "@/assets/icons/question_circle.svg";
import appearance from "@/assets/icons/paint_brush.svg";
import conversion from "@/assets/icons/text_edit_style.svg";
import dictionary from "@/assets/icons/book.svg";
import general from "@/assets/icons/settings.svg";
import keys from "@/assets/icons/laptop.svg";
import zenzai from "@/assets/icons/bot.svg";

export const MENU = [
    { title: "全般", url: "/", icon: general },
    { title: "変換", url: "/conversion", icon: conversion },
    { title: "ユーザー辞書", url: "/dictionary", icon: dictionary },
    { title: "キー設定", url: "/keys", icon: keys },
    { title: "外観", url: "/appearance", icon: appearance },
    { title: "Zenzai", url: "/zenzai", icon: zenzai },
    { title: "バージョン", url: "/about", icon: about },
];
