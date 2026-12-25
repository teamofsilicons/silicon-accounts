"use client";
import {useEffect} from "react";
import {Alert} from "@/components/silicon-ui/alert/alert";
import {useNavigationGuard} from "@/lib/navigation-guard";
import {ApiError} from "@/lib/api/errors";

export function Failure({error}:{error:unknown}){
  if(error==null)return null;
  // Our own checks throw plain Errors: their message is the whole story, not a page failure to report.
  if(error instanceof Error&&!(error instanceof ApiError))return <Alert tone="danger" title={error.message}/>;
  const problem=ApiError.from(error);
  return <Alert tone="danger" title={problem.message}>{problem.hint}</Alert>;
}

export function useLeaveGuard(active:boolean,description:string){
  useNavigationGuard(active?{question:{title:"Leave this page?",description}}:null);
  useEffect(()=>{
    if(!active)return;
    const warn=(event:BeforeUnloadEvent)=>event.preventDefault();
    window.addEventListener("beforeunload",warn);return()=>window.removeEventListener("beforeunload",warn);
  },[active]);
}
